use std::{array, collections::VecDeque, future::Future, io::ErrorKind, mem, time::Instant};

use bytes::BytesMut;
#[cfg(unix)]
use libc::{EBADF, EMSGSIZE};
use mpath_core::MpSession;
use mpath_link::{AsyncLink, Error as LinkError, LinkAddr, LinkCaps, LinkKind, LinkMeta, RxMeta};
use qio::{Either, select};

use super::slab::{LocalSlabPool, SLAB_CAP, SlabPage};

/// Pages preallocated per reactor `LocalSlabPool`.
pub(crate) const SLAB_PREALLOC: usize = 64;
/// Payload buffer cap for `UDP_GRO` batched socket receives (64 KiB).
pub(crate) const GRO_RX_CAP: usize = 65_536;
/// Contiguous arena chunk capacity for zero-copy inbound data slicing.
pub(crate) const RX_ARENA_CAP: usize = 32 * 1024;
/// Reusable `BytesMut` receive pages for zero-copy datagram draining.
pub(crate) struct BytesRxDrainBuf {
  use_gro: bool,
  page_cap: usize,
  rx_mtu_cap: usize,
  mmsg_batch: usize,
  use_mmsg: bool,
  page_li: Vec<BytesMut>,
  meta_arr: [RxMeta; RX_MMSG_BATCH],
}

impl BytesRxDrainBuf {
  pub(crate) fn new(meta: &LinkMeta, extra_hdr: usize) -> Self {
    let use_gro = meta.caps.contains(LinkCaps::GRO);
    let mmsg_batch = if use_gro {
      GRO_MMSG_BATCH
    } else {
      RX_MMSG_BATCH
    };
    let rx_mtu_cap = usize::from(meta.mtu)
      .saturating_add(extra_hdr)
      .saturating_add(64);
    let page_cap = if use_gro {
      GRO_RX_CAP
    } else {
      RX_ARENA_CAP.max(rx_mtu_cap)
    };
    Self {
      use_gro,
      page_cap,
      rx_mtu_cap,
      mmsg_batch,
      use_mmsg: true,
      page_li: Vec::with_capacity(mmsg_batch),
      meta_arr: [RxMeta {
        len: 0,
        src: LinkAddr::unspec(LinkKind::UdpV4),
        gso_seg: 0,
        ecn: 0,
      }; RX_MMSG_BATCH],
    }
  }

  fn new_page(cap: usize) -> BytesMut {
    let mut page = BytesMut::with_capacity(cap);
    page.resize(cap, 0);
    page
  }

  /// Capacity for a first-completion `BytesMut` page.
  pub(crate) fn page_cap(&self) -> usize {
    self.page_cap
  }

  /// Minimum capacity that avoids truncating the next first completion.
  pub(crate) fn recv_cap(&self) -> usize {
    if self.use_gro {
      self.page_cap
    } else {
      self.rx_mtu_cap
    }
  }

  fn ensure_pages(&mut self, need: usize) {
    let required = if self.use_gro {
      self.page_cap
    } else {
      self.rx_mtu_cap
    };
    while self.page_li.len() < need {
      self.page_li.push(Self::new_page(self.page_cap));
    }
    for page in &mut self.page_li[..need] {
      if page.len() < required {
        *page = Self::new_page(self.page_cap);
      }
    }
  }

  /// Drains queued datagrams into mutable slices. Returns `None` when batch
  /// receive is unsupported, letting the caller fall back to pages.
  pub(crate) fn drain_after_first<L: AsyncLink<SlabPage>>(
    &mut self,
    link: &L,
    mut on_pkt: impl FnMut(BytesMut, RxMeta),
  ) -> Option<usize> {
    if !self.use_mmsg {
      return None;
    }
    let mut drained = 0usize;
    while drained < RX_DRAIN_MAX {
      // Grow the batch with observed traffic instead of pre-allocating up to
      // `mmsg_batch * page_cap` (2 MiB) on an idle socket.
      let target = self.page_li.len().clamp(4, self.mmsg_batch);
      let need = (RX_DRAIN_MAX - drained).min(target);
      self.ensure_pages(need);
      let mmsg_res = {
        let mut it = self.page_li.iter_mut();
        let mut slice_arr: [&mut [u8]; RX_MMSG_BATCH] =
          array::from_fn(|_| it.next().map_or(&mut [][..], BytesMut::as_mut));
        link.try_recv_mmsg(&mut slice_arr[..need], &mut self.meta_arr[..need])
      };
      match mmsg_res {
        Some(Ok(n)) => {
          let take = n.min(need);
          drained += take;
          for idx in 0..take {
            let meta = self.meta_arr[idx];
            let len = meta.len.min(self.page_li[idx].len());
            let packet = self.page_li[idx].split_to(len);
            on_pkt(packet, meta);
          }
          if take < need {
            break;
          }
          if self.page_li.len() < self.mmsg_batch {
            let grow = self
              .page_li
              .len()
              .saturating_mul(2)
              .clamp(4, self.mmsg_batch);
            while self.page_li.len() < grow {
              self.page_li.push(Self::new_page(self.page_cap));
            }
          }
        }
        None => {
          self.use_mmsg = false;
          return None;
        }
        Some(Err(_)) => break,
      }
    }
    Some(drained)
  }
}

/// Outcome of one zero-copy receive step.
pub(crate) enum BytesRxStep {
  /// One completion (plus whatever was already queued) was delivered.
  Filled,
  /// The completion was delivered, but the batch drain is unavailable.
  BatchUnsupported,
  /// The link cannot receive into `BytesMut`; fall back to slab pages.
  Unsupported,
  /// The stop signal fired while awaiting the completion.
  Stopped,
  /// A non-fatal link error; the caller decides whether to retry.
  Failed(LinkError),
}

/// Awaits one `Bytes` completion into `spare`, hands it to `on_pkt`, then
/// drains anything already queued. The single-connection driver and the mux
/// share this protocol so their receive ladders cannot diverge.
pub(crate) async fn recv_bytes_step<L, S, F>(
  link: &L,
  stop: S,
  drain: &mut BytesRxDrainBuf,
  spare: &mut BytesMut,
  mut on_pkt: F,
) -> BytesRxStep
where
  L: AsyncLink<SlabPage>,
  S: Future<Output = ()>,
  F: FnMut(BytesMut, RxMeta),
{
  if spare.capacity() < drain.recv_cap() {
    *spare = BytesMut::with_capacity(drain.page_cap());
  }
  let rx_fut = link.recv_meta_bytes(mem::take(spare));
  let Either::Right((res, buf)) = select(stop, rx_fut).await else {
    return BytesRxStep::Stopped;
  };
  match res {
    Ok(meta) => {
      let mut rest = buf;
      let packet = rest.split_to(meta.len.min(rest.len()));
      *spare = rest;
      on_pkt(packet, meta);
      match drain.drain_after_first(link, &mut on_pkt) {
        Some(_) => BytesRxStep::Filled,
        None => BytesRxStep::BatchUnsupported,
      }
    }
    Err(LinkError::Unsupported) => {
      *spare = buf;
      BytesRxStep::Unsupported
    }
    Err(err) => {
      *spare = buf;
      BytesRxStep::Failed(err)
    }
  }
}
/// Max non-blocking UDP datagrams drained per RX completion wakeup.
pub(crate) const RX_DRAIN_MAX: usize = 64;
/// Batch size for non-blocking `recvmmsg` / `sendmmsg` calls (matches `qio_udp::BATCH_CAP`).
pub(crate) const RX_MMSG_BATCH: usize = 64;
/// Bounded `recvmmsg` batch when `UDP_GRO` uses 64 KiB pages (8 * 64 KiB = 512 KiB per socket).
pub(crate) const GRO_MMSG_BATCH: usize = 8;
pub(crate) const TX_MMSG_BATCH: usize = 64;
/// Max UDP segments packed into a single Linux `UDP_SEGMENT` GSO send.
pub(crate) const GSO_SEG_MAX: usize = 44;
/// Total payload ceiling per GSO batch (matches Linux 64 KiB `UDP_SEGMENT` limit).
pub(crate) const GSO_BYTE_MAX: usize = 64_000;
/// Minimum datagram payload eligible for GSO coalescing.
pub(crate) const GSO_SEG_MIN: usize = 64;

#[cfg(windows)]
const WSAEMSGSIZE: i32 = 10040;

/// Outcome of one non-blocking transmit drain pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TxProgress {
  /// Every queued page was accepted by the carrier.
  Drained,
  /// The carrier cannot make progress without waiting.
  Blocked,
  /// The carrier reported an unrecoverable send error.
  Fatal,
}

/// True once every queued application write has been handed to the session and
/// the session has no buffered or unacknowledged bytes left.
pub(crate) fn tx_drained(session: &MpSession, pending_empty: bool) -> bool {
  pending_empty && !session.has_tx_backlog()
}

/// True when a deferred `close()` may proceed: the flush completed or its
/// grace deadline elapsed. Shared by the single-conn driver and the mux so
/// both carriers apply the same teardown policy.
pub(crate) fn close_due(
  session: &MpSession,
  pending_empty: bool,
  now: Instant,
  deadline: Instant,
) -> bool {
  now >= deadline || tx_drained(session, pending_empty)
}

/// True only when a socket error means the link/fd is permanently dead;
/// transient ICMP errors (`ECONNREFUSED`, `EMSGSIZE`, `EHOSTUNREACH`,
/// `EAGAIN`, `EINTR`) must never tear down an RX loop.
pub(crate) fn is_fatal_rx_err(err: &LinkError, is_reliable: bool) -> bool {
  match err {
    LinkError::Closed => true,
    LinkError::MsgTooLarge { .. } if is_reliable => true,
    LinkError::Io(io_err) => {
      #[cfg(unix)]
      let bad_fd = io_err.raw_os_error() == Some(EBADF);
      #[cfg(not(unix))]
      let bad_fd = false;
      let reliable_lost = is_reliable
        && matches!(
          io_err.kind(),
          ErrorKind::BrokenPipe
            | ErrorKind::ConnectionReset
            | ErrorKind::ConnectionAborted
            | ErrorKind::NotConnected
            | ErrorKind::UnexpectedEof
        );
      reliable_lost || bad_fd
    }
    _ => false,
  }
}

/// True when a non-fatal receive error already consumed the offending packet
/// and the next completion can be awaited immediately. Sleeping on a dropped
/// oversized datagram would throttle the socket to one packet per millisecond.
#[inline]
pub(crate) fn is_rx_retry_now(err: &LinkError) -> bool {
  matches!(err, LinkError::MsgTooLarge { .. })
    || matches!(
      err,
      LinkError::Io(io_err)
        if matches!(io_err.kind(), std::io::ErrorKind::Interrupted | std::io::ErrorKind::WouldBlock)
    )
}

/// Returns `true` when the kernel rejected an oversized datagram (`EMSGSIZE`).
#[inline]
pub(crate) fn is_emsgsize_err(err: &LinkError) -> bool {
  match err {
    LinkError::MsgTooLarge { .. } => true,
    LinkError::Io(io_err) => {
      #[cfg(unix)]
      {
        io_err.raw_os_error() == Some(EMSGSIZE)
      }
      #[cfg(windows)]
      {
        io_err.raw_os_error() == Some(WSAEMSGSIZE)
      }
      #[cfg(not(any(unix, windows)))]
      {
        let _ = io_err;
        false
      }
    }
    _ => false,
  }
}

/// Returns `true` when a transmit failure is permanently fatal for this carrier.
pub(crate) fn is_fatal_tx_err(err: &LinkError, is_reliable: bool) -> bool {
  match err {
    LinkError::Closed
    | LinkError::Unsupported
    | LinkError::Addr
    | LinkError::SegLen
    | LinkError::Config => true,
    LinkError::Io(io_err) if is_reliable => {
      #[cfg(unix)]
      let bad_fd = io_err.raw_os_error() == Some(EBADF);
      #[cfg(not(unix))]
      let bad_fd = false;
      bad_fd
        || matches!(
          io_err.kind(),
          ErrorKind::BrokenPipe
            | ErrorKind::ConnectionReset
            | ErrorKind::ConnectionAborted
            | ErrorKind::NotConnected
            | ErrorKind::UnexpectedEof
        )
    }
    _ => false,
  }
}

fn try_flush_gso<L: AsyncLink<SlabPage>>(
  link: &L,
  remote: LinkAddr,
  pool: &LocalSlabPool,
  queue: &mut VecDeque<SlabPage>,
) -> bool {
  let seg_cap = GSO_SEG_MAX.min(usize::from(link.meta().gso_max_seg));
  if !link.gso_enabled() || seg_cap < 2 || queue.len() < 2 {
    return false;
  }
  let seg_len = queue.front().map_or(0, SlabPage::len);
  if !(GSO_SEG_MIN..=usize::from(u16::MAX)).contains(&seg_len) {
    return false;
  }
  let mut run = 1usize;
  let mut total_byte = seg_len;
  for page in queue.iter().skip(1).take(seg_cap - 1) {
    let next_len = page.len();
    if next_len == 0 || total_byte + next_len > GSO_BYTE_MAX || next_len > seg_len {
      break;
    }
    total_byte += next_len;
    run += 1;
    if next_len < seg_len {
      // Only the final segment of a GSO batch may be shorter than `seg_len`.
      break;
    }
  }
  if run < 2 {
    return false;
  }
  let mut seg_arr: [&[u8]; GSO_SEG_MAX] = [&[]; GSO_SEG_MAX];
  for (slot, page) in seg_arr.iter_mut().zip(queue.iter()).take(run) {
    *slot = page.as_slice();
  }
  let Some(Ok(sent_byte)) = link.try_send_prepared_gso(
    &remote,
    &seg_arr[..run],
    u16::try_from(seg_len).unwrap_or(u16::MAX),
  ) else {
    return false;
  };
  // Backends may accept only a prefix of the vector; consume exactly the
  // segments fully or partially written and keep the rest queued.
  let sent_seg = sent_byte
    .saturating_add(seg_len.saturating_sub(1))
    .checked_div(seg_len)
    .unwrap_or(0)
    .min(run);
  for _ in 0..sent_seg {
    if let Some(page) = queue.pop_front() {
      pool.put(page);
    }
  }
  sent_seg == run
}

fn try_flush_mmsg<L: AsyncLink<SlabPage>>(
  link: &L,
  remote: LinkAddr,
  pool: &LocalSlabPool,
  queue: &mut VecDeque<SlabPage>,
) -> bool {
  let batch_cnt = queue.len().min(TX_MMSG_BATCH);
  if batch_cnt < 2 {
    return false;
  }
  let mut pkt_arr: [&[u8]; TX_MMSG_BATCH] = [&[]; TX_MMSG_BATCH];
  for (slot, page) in pkt_arr.iter_mut().zip(queue.iter()).take(batch_cnt) {
    *slot = page.as_slice();
  }
  match link.try_send_prepared_mmsg(&remote, &pkt_arr[..batch_cnt]) {
    Some(Ok(sent)) if sent > 0 => {
      for _ in 0..sent.min(batch_cnt) {
        if let Some(page) = queue.pop_front() {
          pool.put(page);
        }
      }
      true
    }
    _ => false,
  }
}

/// Drains whatever `(link, remote)` accepts without awaiting, using prepared
/// GSO batches, `sendmmsg`, and non-blocking `sendto` in that order.
pub(crate) fn flush_queue_sync<L: AsyncLink<SlabPage>>(
  link: &L,
  remote: LinkAddr,
  pool: &LocalSlabPool,
  queue: &mut VecDeque<SlabPage>,
  mut on_emsgsize: impl FnMut(usize),
) -> TxProgress {
  loop {
    if queue.is_empty() {
      return TxProgress::Drained;
    }
    if try_flush_gso(link, remote, pool, queue) || try_flush_mmsg(link, remote, pool, queue) {
      continue;
    }
    let Some(page) = queue.front() else {
      return TxProgress::Drained;
    };
    let pkt_len = page.len();
    let Some(res) = link.try_send_prepared_to(&remote, page.as_slice()) else {
      return TxProgress::Blocked;
    };
    if let Some(page) = queue.pop_front() {
      pool.put(page);
    }
    if let Err(err) = res {
      if is_emsgsize_err(&err) {
        on_emsgsize(pkt_len.saturating_sub(link.tx_headroom()));
      } else if is_fatal_tx_err(&err, link.meta().caps.contains(LinkCaps::RELIABLE_STREAM)) {
        return TxProgress::Fatal;
      }
    }
  }
}

/// Drains `queue` over `(link, remote)`, sleeping on `send_prepared_to` only
/// when the kernel queue is full. Returns `true` on fatal TX error.
pub(crate) async fn flush_queue_async<L: AsyncLink<SlabPage>>(
  link: &L,
  remote: LinkAddr,
  pool: &LocalSlabPool,
  queue: &mut VecDeque<SlabPage>,
  mut on_emsgsize: impl FnMut(usize),
) -> bool {
  loop {
    match flush_queue_sync(link, remote, pool, queue, &mut on_emsgsize) {
      TxProgress::Drained => return false,
      TxProgress::Fatal => {
        for rem in queue.drain(..) {
          pool.put(rem);
        }
        return true;
      }
      TxProgress::Blocked => {}
    }
    let Some(page) = queue.pop_front() else {
      return false;
    };
    let pkt_len = page.len();
    let (res, returned) = link.send_prepared_to(&remote, page).await;
    pool.put(returned);
    if let Err(err) = res {
      if is_emsgsize_err(&err) {
        on_emsgsize(pkt_len.saturating_sub(link.tx_headroom()));
      } else if is_fatal_tx_err(&err, link.meta().caps.contains(LinkCaps::RELIABLE_STREAM)) {
        for rem in queue.drain(..) {
          pool.put(rem);
        }
        return true;
      }
    }
  }
}

/// Reusable non-blocking `recvmmsg` / `try_recv_from` drain helper shared across
/// per-connection and multiplexed RX tasks.
pub(crate) struct RxDrainBuf {
  use_gro: bool,
  rx_mtu_cap: usize,
  mmsg_batch: usize,
  use_mmsg: bool,
  page_li: Vec<SlabPage>,
  meta_arr: [RxMeta; RX_MMSG_BATCH],
}

impl RxDrainBuf {
  /// Builds an RX drain buffer sized for `meta` plus `extra_hdr` framing bytes.
  pub(crate) fn new(meta: &LinkMeta, extra_hdr: usize) -> Self {
    let use_gro = meta.caps.contains(LinkCaps::GRO);
    let mmsg_batch = if use_gro {
      GRO_MMSG_BATCH
    } else {
      RX_MMSG_BATCH
    };
    let rx_mtu_cap = usize::from(meta.mtu)
      .saturating_add(extra_hdr)
      .saturating_add(64);
    Self {
      use_gro,
      rx_mtu_cap,
      mmsg_batch,
      use_mmsg: true,
      page_li: Vec::with_capacity(mmsg_batch),
      meta_arr: [RxMeta {
        len: 0,
        src: LinkAddr::unspec(LinkKind::UdpV4),
        gso_seg: 0,
        ecn: 0,
      }; RX_MMSG_BATCH],
    }
  }

  /// Allocates one page sized for `UDP_GRO` or the link's configured MTU.
  pub(crate) fn alloc_page(&self, pool: &LocalSlabPool) -> SlabPage {
    if self.use_gro {
      pool.take_for(GRO_RX_CAP).unwrap_or_else(|| pool.take())
    } else if self.rx_mtu_cap > SLAB_CAP {
      pool
        .take_for(self.rx_mtu_cap)
        .unwrap_or_else(|| pool.take())
    } else {
      pool.take()
    }
  }

  /// Drains up to `RX_DRAIN_MAX` queued datagrams after an initial completion.
  pub(crate) fn drain_after_first<L: AsyncLink<SlabPage>>(
    &mut self,
    link: &L,
    pool: &LocalSlabPool,
    mut on_pkt: impl FnMut(SlabPage, RxMeta),
  ) {
    let mut drained = 0usize;
    if self.use_mmsg {
      while drained < RX_DRAIN_MAX {
        let need = (RX_DRAIN_MAX - drained).min(self.mmsg_batch);
        while self.page_li.len() < need {
          let mut batch_page = self.alloc_page(pool);
          batch_page.prepare_for_rx();
          self.page_li.push(batch_page);
        }
        let mmsg_res = {
          let mut it = self.page_li.iter_mut();
          let mut slice_arr: [&mut [u8]; RX_MMSG_BATCH] =
            array::from_fn(|_| it.next().map_or(&mut [][..], SlabPage::as_mut_slice));
          link.try_recv_mmsg(&mut slice_arr[..need], &mut self.meta_arr[..need])
        };
        match mmsg_res {
          Some(Ok(n)) => {
            let take = n.min(need);
            drained += take;
            for (mut page, &meta) in self.page_li.drain(..take).zip(&self.meta_arr[..take]) {
              page.truncate(meta.len);
              on_pkt(page, meta);
            }
            if take < need {
              break;
            }
          }
          None => {
            self.use_mmsg = false;
            for page in self.page_li.drain(..) {
              pool.put(page);
            }
            break;
          }
          Some(Err(_)) => break,
        }
      }
      return;
    }

    while drained < RX_DRAIN_MAX {
      let mut page = self.alloc_page(pool);
      page.prepare_for_rx();
      let Some(Ok((n, src))) = link.try_recv_from(page.as_mut_slice()) else {
        pool.put(page);
        break;
      };
      page.truncate(n);
      on_pkt(
        page,
        RxMeta {
          len: n,
          src,
          gso_seg: 0,
          ecn: 0,
        },
      );
      drained += 1;
    }
  }
}
