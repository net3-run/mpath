use std::{
  array,
  cell::{Cell, RefCell, RefMut},
  collections::VecDeque,
  future::Future,
  io::ErrorKind,
  mem,
  pin::{Pin, pin},
  rc::Rc,
  result::Result as StdResult,
  task::{Context, Poll},
  time::{Duration, Instant},
};

use bytes::{Bytes, BytesMut};
use ihash::HashMap;
#[cfg(unix)]
use libc::{EBADF, EMSGSIZE};
use mpath_core::{
  Chunk, Error, MpSession, Role, SessionState, SessionStats, TxSink,
  wire::{CloseReason, Header, PacketKind},
};
use mpath_link::{
  AsyncLink, Error as LinkError, LinkAddr, LinkCaps, LinkKind, Result as LinkResult, RxMeta,
};
use mpath_punch::{PunchedPath, select2};
use qio::{
  chan::{OneshotTx, TryRecvErr, TrySendErr},
  spawn_local,
  sync::{AbortFut, AbortSource, Notify},
  time::{sleep, timeout_at},
  yield_now,
};

use super::{
  shard::{CmdRx, DgramTx, ShardCmd, SigRx},
  slab::{LocalSlabPool, SlabPage},
};

/// Reactor tick cap so command channels stay responsive without busy spin.
const TICK_MAX: Duration = Duration::from_millis(50);
/// Sub-ms sleep floor when `next_timer` sits in the past yet nothing could be emitted.
const SPIN_FLOOR: Duration = Duration::from_micros(150);
/// Maximum consecutive non-yielding burst rounds before yielding to sibling tasks.
const BURST_ROUND_MAX: u16 = 4;
/// Pages preallocated per reactor `LocalSlabPool`.
pub(super) const SLAB_PREALLOC: usize = 64;
/// Payload buffer cap for `UDP_GRO` batched socket receives (64 KiB).
const GRO_RX_CAP: usize = 65_536;
#[cfg(windows)]
const WSAEMSGSIZE: i32 = 10040;
/// Contiguous arena chunk capacity for zero-copy inbound `PacketKind::Data` slicing.
pub(super) const RX_ARENA_CAP: usize = 256 * 1024;
/// Max non-blocking UDP datagrams drained per RX completion wakeup.
const RX_DRAIN_MAX: usize = 64;
/// Batch size for non-blocking `recvmmsg` / `sendmmsg` calls (matches `qio_udp::BATCH_CAP`).
const RX_MMSG_BATCH: usize = 64;
/// Bounded `recvmmsg` batch when `UDP_GRO` uses 64 KiB pages (8 * 64 KiB = 512 KiB per socket).
const GRO_MMSG_BATCH: usize = 8;
const TX_MMSG_BATCH: usize = 64;
/// Max UDP segments packed into a single Linux `UDP_SEGMENT` GSO send.
const GSO_SEG_MAX: usize = 44;
/// Total payload ceiling per GSO batch (matches Linux 64 KiB `UDP_SEGMENT` limit).
const GSO_BYTE_MAX: usize = 64_000;
/// Minimum datagram payload eligible for GSO coalescing.
const GSO_SEG_MIN: usize = 64;
/// Grace period to flush already-queued outbound data when all shard handles drop.
const DISCONNECT_DRAIN_MAX: Duration = Duration::from_secs(1);
/// Minimum interval between unchanged state snapshots published to callers.
const PUB_INTERVAL: Duration = Duration::from_millis(20);
/// Interval for advising the OS to reclaim idle arena physical pages.
const SHRINK_INTERVAL: Duration = Duration::from_secs(5);

/// Outcome of one non-blocking transmit drain pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TxProgress {
  /// Every queued page was accepted by the carrier.
  Drained,
  /// The carrier cannot make progress without waiting.
  Blocked,
  /// The carrier reported an unrecoverable send error.
  Fatal,
}

struct SlabTxSink<'a> {
  pool: &'a LocalSlabPool,
  bucket_li: RefMut<'a, Vec<VecDeque<SlabPage>>>,
  staged: Option<SlabPage>,
  did_tx: bool,
}

impl TxSink for SlabTxSink<'_> {
  #[inline]
  fn acquire(&mut self, _path_id: usize, cap: usize) -> Option<&mut [u8]> {
    let mut page = self.pool.take_for(cap)?;
    page.prepare_len(cap);
    self.staged = Some(page);
    self.staged.as_mut().map(SlabPage::as_mut_slice)
  }

  #[inline]
  fn commit(&mut self, path_id: usize, len: usize) -> bool {
    let Some(mut page) = self.staged.take() else {
      return false;
    };
    page.truncate(len);
    if self.bucket_li.len() <= path_id {
      self.bucket_li.resize_with(path_id + 1, VecDeque::new);
    }
    self.bucket_li[path_id].push_back(page);
    self.did_tx = true;
    true
  }

  #[inline]
  fn abort(&mut self, _path_id: usize) {
    self.staged = None;
  }
}

/// True only when a socket error means the link/fd is permanently dead;
/// transient ICMP errors (`ECONNREFUSED`, `EMSGSIZE`, `EHOSTUNREACH`,
/// `EAGAIN`, `EINTR`) must never tear down an RX loop.
fn is_fatal_rx_err(err: &LinkError, is_reliable: bool) -> bool {
  match err {
    LinkError::Closed => true,
    LinkError::MsgTooLarge { .. } if is_reliable => true,
    LinkError::Io(io_err) => {
      #[cfg(unix)]
      let bad_fd = io_err.raw_os_error() == Some(EBADF);
      #[cfg(not(unix))]
      let bad_fd = false;
      io_err.kind() == ErrorKind::BrokenPipe || bad_fd
    }
    _ => false,
  }
}

#[inline]
fn is_emsgsize_err(err: &LinkError) -> bool {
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

fn is_fatal_tx_err(err: &LinkError) -> bool {
  matches!(
    err,
    LinkError::Closed
      | LinkError::Unsupported
      | LinkError::Addr
      | LinkError::SegLen
      | LinkError::Config
  )
}

/// One inbound datagram (or GRO-coalesced run) waiting for the driver.
pub(crate) struct InPkt {
  link_idx: usize,
  src: LinkAddr,
  gso_seg: u16,
  ecn: u8,
  page: SlabPage,
}

/// Driver-published snapshot for callers outside the reactor thread.
pub(crate) struct ConnView {
  pub state: Cell<u8>,
  pub conv: Cell<u32>,
  pub last_recv_at: Cell<Instant>,
  pub stats: RefCell<SessionStats>,
  pub state_notify: Notify,
}

impl ConnView {
  pub fn new() -> Self {
    Self {
      state: Cell::new(0),
      conv: Cell::new(0),
      last_recv_at: Cell::new(Instant::now()),
      stats: RefCell::new(SessionStats::default()),
      state_notify: Notify::new(),
    }
  }

  pub fn publish(&self, session: &MpSession) {
    self.conv.set(session.conv());
    self.last_recv_at.set(session.last_recv_at());
    let next_state = match session.state() {
      SessionState::Handshaking => 0,
      SessionState::Active => 1,
      SessionState::Closed(_) => 2,
    };
    self.state.set(next_state);
    self.stats.replace(session.stats());
    if next_state != 0 {
      self.state_notify.notify_waiter_li();
    }
  }

  pub fn state(&self) -> u8 {
    self.state.get()
  }
}

/// Races one receive future against reactor shutdown so blocked RX tasks wake
/// as soon as the driver stops.
struct OrStop<'a, F> {
  wait: AbortFut<'a>,
  fut: Pin<&'a mut F>,
}

impl<F: Future> Future for OrStop<'_, F> {
  type Output = Option<F::Output>;

  fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
    // SAFETY: the fields are only accessed through mutable references and never
    // moved out, so both pinned futures keep their original addresses.
    let me = unsafe { self.get_unchecked_mut() };
    // SAFETY: `wait` has not been moved since `OrStop` was pinned.
    let wait = unsafe { Pin::new_unchecked(&mut me.wait) };
    if wait.poll(cx).is_ready() {
      return Poll::Ready(None);
    }
    if let Poll::Ready(out) = me.fut.as_mut().poll(cx) {
      return Poll::Ready(Some(out));
    }
    Poll::Pending
  }
}

/// Reactor-owned core: sans-I/O session, links, slab pool, inbox and shard channels.
pub(crate) struct Core<L: AsyncLink<SlabPage>> {
  pub session: RefCell<MpSession>,
  pub inbox: RefCell<Vec<InPkt>>,
  pub pool: LocalSlabPool,
  pub tx_bucket_li: RefCell<Vec<VecDeque<SlabPage>>>,
  /// Paths with a detached TX flush task in flight; their queued pages stay
  /// untouched until that task drains them, preserving per-path ordering.
  pub tx_busy: RefCell<Vec<bool>>,
  pub pending_send: RefCell<VecDeque<(u32, Bytes, bool)>>,
  pub rx_arena: RefCell<BytesMut>,
  pub stop: AbortSource,
  pub disconnected_deadline: Cell<Option<Instant>>,
  pub tx_close_deadline: Cell<Option<Instant>>,
  pub base: Instant,
  pub last_pub: Cell<Instant>,
  pub last_pub_state: Cell<u8>,
  pub last_shrink: Cell<Instant>,
  pub close_waiter_li: RefCell<Vec<OneshotTx<()>>>,
  pub link_li: RefCell<Vec<Rc<L>>>,
  /// Path id -> `(link_idx, remote)`; mirrored for the transmit pump.
  pub bind_li: RefCell<Vec<(usize, LinkAddr)>>,
  /// Reverse O(1) lookup `(link_idx, remote) -> path_id`.
  pub path_map: RefCell<HashMap<(usize, LinkAddr), usize>>,
  /// Held `Chunk` when `chunk_tx` is temporarily full; retried next round.
  pub pending_chunk: RefCell<Option<Chunk>>,
  pub chunk_tx: super::shard::ChunkTx,
  pub dgram_tx: DgramTx,
  pub cmd_rx: CmdRx,
  pub local_notify: Notify,
  pub view: Rc<ConnView>,
}

impl<L: AsyncLink<SlabPage> + 'static> Core<L> {
  fn find_path(&self, link_idx: usize, remote: LinkAddr) -> Option<usize> {
    self.path_map.borrow().get(&(link_idx, remote)).copied()
  }

  fn register_path(&self, link_idx: usize, remote: LinkAddr, now: Instant) -> Option<usize> {
    let idx16 = u16::try_from(link_idx).ok()?;
    let (caps, mtu) = self
      .link_li
      .borrow()
      .get(link_idx)
      .map_or((LinkCaps::NONE, 0), |l| {
        let meta = l.meta();
        (meta.caps, meta.mtu)
      });
    let path_id = self
      .session
      .borrow_mut()
      .add_path_with_meta(idx16, remote, caps, mtu, now)
      .ok()?;
    let mut bind_li = self.bind_li.borrow_mut();
    if path_id == bind_li.len() {
      bind_li.push((link_idx, remote));
    }
    self
      .path_map
      .borrow_mut()
      .insert((link_idx, remote), path_id);
    Some(path_id)
  }

  /// Path id for `(link_idx, src)`; validates header/conv before path creation
  /// and migrates NAT-rebound peers in place.
  fn route(&self, link_idx: usize, src: LinkAddr, data: &[u8], now: Instant) -> Option<usize> {
    if let Some(path_id) = self.find_path(link_idx, src) {
      return Some(path_id);
    }
    let header = Header::decode_slice(data).ok()?;
    let (role, session_state, conv, known_peer, path_cnt, path_max) = {
      let session = self.session.borrow();
      (
        session.role(),
        session.state(),
        session.conv(),
        session.is_known_peer(src),
        session.path_li_len(),
        session.path_max(),
      )
    };
    let header_ok = match session_state {
      SessionState::Closed(_) => false,
      SessionState::Handshaking => role == Role::Server && header.kind == PacketKind::Hello,
      SessionState::Active => {
        (role == Role::Server && header.kind == PacketKind::Hello) || header.conv_id == conv
      }
    };
    if !header_ok {
      return None;
    }
    if matches!(session_state, SessionState::Active) && !known_peer && header.conv_id == conv {
      let matched = self
        .session
        .borrow()
        .find_rebind_path(link_idx, src, header.path_slot);
      if let Some((old_id, old_remote)) = matched {
        if let Some(entry) = self.bind_li.borrow_mut().get_mut(old_id) {
          *entry = (link_idx, src);
        }
        {
          let mut map = self.path_map.borrow_mut();
          map.remove(&(link_idx, old_remote));
          map.insert((link_idx, src), old_id);
        }
        self.session.borrow_mut().rebind_path(old_id, src, now);
        return Some(old_id);
      }
    }
    if path_cnt >= path_max || (role != Role::Server && !known_peer) {
      return None;
    }
    self.register_path(link_idx, src, now)
  }

  fn try_add_path(&self, link_idx: usize, remote: LinkAddr, now: Instant) {
    if self.find_path(link_idx, remote).is_some() {
      return;
    }
    let _ = self.register_path(link_idx, remote, now);
  }

  /// Expands to peer-advertised ports after establishment.
  fn expand(&self, now: Instant) {
    let base = self.bind_li.borrow().first().map(|(_, remote)| *remote);
    let Some(base) = base else {
      return;
    };
    let link_cnt = self.link_li.borrow().len();
    let pair_li = self
      .session
      .borrow_mut()
      .plan_peer_port_expansion(base, link_cnt);
    for (link_idx, remote) in pair_li {
      self.try_add_path(link_idx, remote, now);
    }
  }

  fn enqueue_send(&self, stream: u32, data: Bytes, fin: bool) -> StdResult<(), (Error, Bytes)> {
    let mut session = self.session.borrow_mut();
    session.queue_send_or_return(stream, data)?;
    if fin {
      let _ = session.finish_stream(stream);
    }
    Ok(())
  }

  /// Drains pending backpressured sends first, then worker commands.
  fn apply_cmd_li(&self, now: Instant) {
    let mut pending = mem::take(&mut *self.pending_send.borrow_mut());
    while let Some((stream, data, fin)) = pending.pop_front() {
      if let Err((Error::WindowFull, returned)) = self.enqueue_send(stream, data, fin) {
        pending.push_front((stream, returned, fin));
        *self.pending_send.borrow_mut() = pending;
        return;
      }
    }
    if self.disconnected_deadline.get().is_some() {
      return;
    }
    loop {
      match self.cmd_rx.try_recv() {
        Ok(ShardCmd::Send { stream, data, fin }) => {
          if let Err((Error::WindowFull, returned)) = self.enqueue_send(stream, data, fin) {
            self
              .pending_send
              .borrow_mut()
              .push_back((stream, returned, fin));
            return;
          }
        }
        Ok(ShardCmd::SendDgram(data)) => {
          let _ = self.session.borrow_mut().queue_datagram(data);
        }
        Ok(ShardCmd::SetClass { stream, class }) => {
          let _ = self.session.borrow_mut().set_stream_class(stream, class);
        }
        Ok(ShardCmd::SwitchCc(mode)) => {
          self.session.borrow_mut().set_congestion_mode(mode, now);
        }
        Ok(ShardCmd::Open {
          class,
          ordered,
          reply,
        }) => {
          let id = self.session.borrow_mut().open_stream(class, ordered);
          let _ = reply.send(id);
        }
        Ok(ShardCmd::Close { reply }) => {
          self.close_waiter_li.borrow_mut().push(reply);
          self.session.borrow_mut().close(CloseReason::Normal, now);
        }
        Err(TryRecvErr::Empty) => return,
        Err(TryRecvErr::Closed) => {
          if self.disconnected_deadline.get().is_none() {
            self
              .disconnected_deadline
              .set(Some(now + DISCONNECT_DRAIN_MAX));
          }
          return;
        }
      }
    }
  }

  /// Delivers one single-datagram slice (or split GRO segment) into `session`.
  fn deliver_datagram(&self, path_id: usize, slice: &[u8], ecn: u8, now: Instant) {
    let accepted = if slice.len() >= 2 && slice[1] == PacketKind::Data.to_u8() {
      let raw = {
        let mut arena = self.rx_arena.borrow_mut();
        if arena.capacity() < slice.len() {
          *arena = BytesMut::with_capacity(RX_ARENA_CAP.max(slice.len()));
        }
        arena.extend_from_slice(slice);
        arena.split().freeze()
      };
      self
        .session
        .borrow_mut()
        .on_datagram_bytes(path_id, raw, now)
    } else {
      self.session.borrow_mut().on_datagram(path_id, slice, now)
    };
    if let Ok(n) = accepted
      && n > 0
      && (ecn & 0x03) == 0x03
    {
      self.session.borrow_mut().on_ecn_ce(path_id, now);
    }
  }

  /// Feeds inbound datagrams (including kernel `UDP_GRO` coalesced batches)
  /// into the session and returns slab pages to the pool.
  fn drain_inbox(&self, now: Instant) {
    let mut inbox = mem::take(&mut *self.inbox.borrow_mut());
    for pkt in inbox.drain(..) {
      let slice = pkt.page.as_slice();
      let seg_len = usize::from(pkt.gso_seg);
      if seg_len > 0 && slice.len() > seg_len {
        for seg in slice.chunks(seg_len) {
          if let Some(path_id) = self.route(pkt.link_idx, pkt.src, seg, now) {
            self.deliver_datagram(path_id, seg, pkt.ecn, now);
          }
        }
      } else if let Some(path_id) = self.route(pkt.link_idx, pkt.src, slice, now) {
        self.deliver_datagram(path_id, slice, pkt.ecn, now);
      }
      self.pool.put(pkt.page);
    }
    let mut cur = self.inbox.borrow_mut();
    if cur.is_empty() {
      *cur = inbox;
    }
  }

  /// Hands delivered chunks to the bounded shard channel without dropping on
  /// backpressure.
  fn deliver_chunk_li(&self) {
    loop {
      let item = {
        let mut pending = self.pending_chunk.borrow_mut();
        if let Some(c) = pending.take() {
          c
        } else {
          let Some(c) = self.session.borrow_mut().poll_chunk() else {
            return;
          };
          c
        }
      };
      if let Err(err) = self.chunk_tx.try_send(item) {
        if let TrySendErr::Full(returned) = err {
          *self.pending_chunk.borrow_mut() = Some(returned);
        }
        return;
      }
    }
  }

  /// Attempts one Linux `UDP_SEGMENT` coalesced send from the front of `queue`.
  fn try_flush_gso(&self, link: &L, remote: LinkAddr, queue: &mut VecDeque<SlabPage>) -> bool {
    let seg_cap = GSO_SEG_MAX.min(usize::from(link.meta().gso_max_seg));
    if !link.gso_enabled() || seg_cap < 2 || queue.len() < 2 {
      return false;
    }
    let seg_len = queue.front().map_or(0, SlabPage::len);
    if !(GSO_SEG_MIN..=usize::from(u16::MAX)).contains(&seg_len) {
      return false;
    }
    let mut run = 1usize;
    let mut total_bytes = seg_len;
    for page in queue.iter().skip(1).take(seg_cap - 1) {
      let next_len = page.len();
      if next_len == 0 || total_bytes + next_len > GSO_BYTE_MAX || next_len > seg_len {
        break;
      }
      total_bytes += next_len;
      run += 1;
      if next_len < seg_len {
        // Only the final segment of a GSO batch may be shorter than `seg_len`.
        break;
      }
    }
    if run < 2 {
      return false;
    }
    let seg_li: [&[u8]; GSO_SEG_MAX] = {
      let mut arr: [&[u8]; GSO_SEG_MAX] = [&[]; GSO_SEG_MAX];
      for (slot, page) in arr.iter_mut().zip(queue.iter()).take(run) {
        *slot = page.as_slice();
      }
      arr
    };
    let ok = matches!(
      link.try_send_gso_vectored(
        &remote,
        &seg_li[..run],
        u16::try_from(seg_len).unwrap_or(u16::MAX),
      ),
      Some(Ok(_))
    );
    if ok {
      for _ in 0..run {
        if let Some(page) = queue.pop_front() {
          self.pool.put(page);
        }
      }
    }
    ok
  }

  /// Attempts one batched non-blocking `sendmmsg` flush across queued pages.
  fn try_flush_mmsg(&self, link: &L, remote: LinkAddr, queue: &mut VecDeque<SlabPage>) -> bool {
    let batch_cnt = queue.len().min(TX_MMSG_BATCH);
    if batch_cnt < 2 {
      return false;
    }
    let mut pkt_arr: [&[u8]; TX_MMSG_BATCH] = [&[]; TX_MMSG_BATCH];
    for (slot, page) in pkt_arr.iter_mut().zip(queue.iter()).take(batch_cnt) {
      *slot = page.as_slice();
    }
    match link.try_send_mmsg(&remote, &pkt_arr[..batch_cnt]) {
      Some(Ok(sent)) if sent > 0 => {
        let take = sent.min(batch_cnt);
        for _ in 0..take {
          if let Some(page) = queue.pop_front() {
            self.pool.put(page);
          }
        }
        true
      }
      _ => false,
    }
  }

  /// Handles one TX outcome: feeds `EMSGSIZE` back into PMTUD in 0 RTT and
  /// returns `true` when the error is permanently fatal for this link.
  fn handle_tx_outcome(&self, path_id: usize, pkt_len: usize, res: &LinkResult<usize>) -> bool {
    let Err(err) = res else {
      return false;
    };
    if is_emsgsize_err(err) {
      self
        .session
        .borrow_mut()
        .on_path_emsgsize(path_id, pkt_len, Instant::now());
      self.local_notify.notify_one();
      return false;
    }
    is_fatal_tx_err(err)
  }

  /// Drains whatever `(link, remote)` accepts without awaiting, using GSO
  /// batches, `sendmmsg`, and synchronous non-blocking `sendto` in that order.
  fn flush_path_queue_now(
    &self,
    path_id: usize,
    link: &L,
    remote: LinkAddr,
    queue: &mut VecDeque<SlabPage>,
  ) -> TxProgress {
    loop {
      if queue.is_empty() {
        return TxProgress::Drained;
      }
      if self.try_flush_gso(link, remote, queue) || self.try_flush_mmsg(link, remote, queue) {
        continue;
      }
      let Some(page) = queue.front() else {
        return TxProgress::Drained;
      };
      let pkt_len = page.len();
      let Some(res) = link.try_send_to(&remote, page.as_slice()) else {
        return TxProgress::Blocked;
      };
      if let Some(page) = queue.pop_front() {
        self.pool.put(page);
      }
      if self.handle_tx_outcome(path_id, pkt_len, &res) {
        return TxProgress::Fatal;
      }
    }
  }

  /// Drains `queue` over `(link, remote)` without blocking while possible and
  /// only awaits `send_to` for the head page that the kernel could not take,
  /// recycling every page.
  async fn flush_path_queue(
    &self,
    path_id: usize,
    link: &L,
    remote: LinkAddr,
    queue: &mut VecDeque<SlabPage>,
  ) {
    loop {
      match self.flush_path_queue_now(path_id, link, remote, queue) {
        TxProgress::Drained => return,
        TxProgress::Fatal => {
          queue.clear();
          return;
        }
        TxProgress::Blocked => {}
      }
      let Some(page) = queue.pop_front() else {
        return;
      };
      let pkt_len = page.len();
      let (res, returned) = link.send_to(&remote, page).await;
      self.pool.put(returned);
      if self.handle_tx_outcome(path_id, pkt_len, &res) {
        queue.clear();
        return;
      }
    }
  }

  /// Starts one detached flush task per blocked path so a slow TCP stream or a
  /// full UDP queue never freezes the shared driver round.
  fn dispatch_tx(&self, core: &Rc<Self>) {
    let path_cnt = self
      .bind_li
      .borrow()
      .len()
      .min(self.tx_bucket_li.borrow().len());
    {
      let mut busy = self.tx_busy.borrow_mut();
      if busy.len() < path_cnt {
        busy.resize(path_cnt, false);
      }
    }
    for want_reliable in [false, true] {
      for path_id in 0..path_cnt {
        if self.tx_bucket_li.borrow()[path_id].is_empty()
          || self.tx_busy.borrow().get(path_id).copied().unwrap_or(false)
        {
          continue;
        }
        let target = self
          .bind_li
          .borrow()
          .get(path_id)
          .copied()
          .and_then(|(link_idx, remote)| {
            self
              .link_li
              .borrow()
              .get(link_idx)
              .cloned()
              .map(|link| (link, remote))
          });
        let Some((link, remote)) = target else {
          self.tx_bucket_li.borrow_mut()[path_id].clear();
          continue;
        };
        let is_reliable = link.meta().caps.contains(LinkCaps::RELIABLE_STREAM);
        if is_reliable != want_reliable {
          continue;
        }
        let progress = {
          let mut bucket_li = self.tx_bucket_li.borrow_mut();
          self.flush_path_queue_now(path_id, link.as_ref(), remote, &mut bucket_li[path_id])
        };
        match progress {
          TxProgress::Drained => {}
          TxProgress::Fatal => self.tx_bucket_li.borrow_mut()[path_id].clear(),
          TxProgress::Blocked => Self::spawn_tx_flush(core, path_id, link, remote),
        }
      }
    }
  }

  /// Moves queued pages of `path_id` into a detached TX task; pages emitted
  /// while it runs are appended to the same bucket and picked up in order.
  fn spawn_tx_flush(core: &Rc<Self>, path_id: usize, link: Rc<L>, remote: LinkAddr) {
    {
      let mut busy = core.tx_busy.borrow_mut();
      if busy.len() <= path_id {
        busy.resize(path_id + 1, false);
      }
      if busy[path_id] {
        return;
      }
      busy[path_id] = true;
    }
    let core = Rc::clone(core);
    spawn_local(async move {
      loop {
        let mut queue = {
          let mut bucket_li = core.tx_bucket_li.borrow_mut();
          bucket_li
            .get_mut(path_id)
            .map(mem::take)
            .unwrap_or_default()
        };
        if queue.is_empty() {
          break;
        }
        let stopped = {
          let wait = core.stop.aborted();
          let mut fut = pin!(core.flush_path_queue(path_id, link.as_ref(), remote, &mut queue));
          OrStop {
            wait,
            fut: fut.as_mut(),
          }
          .await
          .is_none()
        };
        if stopped {
          for page in queue.drain(..) {
            core.pool.put(page);
          }
          break;
        }
        if !queue.is_empty() {
          queue.clear();
        }
      }
      core.tx_busy.borrow_mut()[path_id] = false;
      core.local_notify.notify_one();
    })
    .detach();
  }

  /// Forwards delivered unreliable datagrams without blocking the driver.
  fn deliver_dgram_li(&self) {
    loop {
      let Some(dgram) = self.session.borrow_mut().poll_datagram() else {
        return;
      };
      if self.dgram_tx.try_send(dgram).is_err() {
        return;
      }
    }
  }

  /// One driver round; returns `(alive, emitted_any)`.
  fn drive(&self, core: &Rc<Self>, now: Instant) -> (bool, bool) {
    // Process incoming ACKs/window updates first to free send window before pumping commands.
    self.drain_inbox(now);
    self.apply_cmd_li(now);
    self.expand(now);
    self.deliver_dgram_li();
    self.deliver_chunk_li();
    // Close only after queued writes flush/ack or once the disconnect grace window expires.
    if let Some(deadline) = self.disconnected_deadline.get()
      && !self.session.borrow().is_closed()
      && (now >= deadline
        || (self.pending_send.borrow().is_empty() && !self.session.borrow().has_tx_backlog()))
    {
      self.session.borrow_mut().close(CloseReason::Normal, now);
    }
    // Encode datagrams directly into `tx_bucket_li` pooled slab pages via `TxSink`.
    let did_tx = {
      let mut sink = SlabTxSink {
        pool: &self.pool,
        bucket_li: self.tx_bucket_li.borrow_mut(),
        staged: None,
        did_tx: false,
      };
      self.session.borrow_mut().poll_transmit_into(now, &mut sink);
      sink.did_tx
    };
    if did_tx {
      self.dispatch_tx(core);
    }
    {
      let session = self.session.borrow();
      let state_tag = match session.state() {
        SessionState::Handshaking => 0u8,
        SessionState::Active => 1u8,
        SessionState::Closed(_) => 2u8,
      };
      if state_tag != self.last_pub_state.get()
        || now.saturating_duration_since(self.last_pub.get()) >= PUB_INTERVAL
      {
        self.last_pub_state.set(state_tag);
        self.last_pub.set(now);
        self.view.publish(&session);
      }
    }
    if now.saturating_duration_since(self.last_shrink.get()) >= SHRINK_INTERVAL {
      self.last_shrink.set(now);
      let now_ns = now.saturating_duration_since(self.base).as_nanos() as u64;
      let _ = self.pool.trim_idle_rss(now_ns);
    }
    // Wait up to `DISCONNECT_DRAIN_MAX` for detached TX tasks, then abort any dead links
    // so `close().await` cannot wedge forever on a half-open carrier.
    let tx_idle = self.tx_busy.borrow().iter().all(|busy| !*busy)
      && self.tx_bucket_li.borrow().iter().all(VecDeque::is_empty);
    let closed_ready = {
      let session = self.session.borrow();
      let session_closed = session.is_closed() && !session.close_pending();
      if !session_closed {
        self.tx_close_deadline.set(None);
        false
      } else if tx_idle {
        true
      } else {
        let limit = match self.tx_close_deadline.get() {
          Some(dl) => dl,
          None => {
            let dl = now + DISCONNECT_DRAIN_MAX;
            self.tx_close_deadline.set(Some(dl));
            dl
          }
        };
        now >= limit
      }
    };
    let alive = !closed_ready;
    if closed_ready {
      for reply in self.close_waiter_li.borrow_mut().drain(..) {
        let _ = reply.send(());
      }
    }
    (alive, did_tx)
  }
}

/// Hot-adds a newly punched link to a live reactor core and spawns its RX task.
pub(crate) fn add_punched_path<L: AsyncLink<SlabPage> + 'static>(
  core: &Rc<Core<L>>,
  path: PunchedPath<L>,
) -> StdResult<usize, Error> {
  if core.stop.is_aborted() {
    return Err(Error::Closed(CloseReason::Normal));
  }
  {
    let session = core.session.borrow();
    if session.path_li_len() >= session.path_max() {
      return Err(Error::NoPath);
    }
  }
  let link_idx = core.link_li.borrow().len();
  let idx16 = u16::try_from(link_idx).map_err(|_| Error::NoPath)?;
  let meta = path.link.meta();
  let caps = meta.caps;
  let mtu = meta.mtu;
  let now = Instant::now();
  let path_id = {
    let mut session = core.session.borrow_mut();
    session.register_peer_addr(path.remote);
    session.add_path_with_meta(idx16, path.remote, caps, mtu, now)?
  };
  core.link_li.borrow_mut().push(Rc::new(path.link));
  {
    let mut bind_li = core.bind_li.borrow_mut();
    if path_id == bind_li.len() {
      bind_li.push((link_idx, path.remote));
    }
  }
  core
    .path_map
    .borrow_mut()
    .insert((link_idx, path.remote), path_id);
  spawn_rx_task(Rc::clone(core), link_idx);
  core.local_notify.notify_waiter_li();
  Ok(path_id)
}

/// Spawns one RX loop task for `core.link_li[link_idx]` on the current `qio` runtime.
pub(crate) fn spawn_rx_task<L: AsyncLink<SlabPage> + 'static>(core: Rc<Core<L>>, link_idx: usize) {
  spawn_local(async move {
    let Some(link) = core.link_li.borrow().get(link_idx).cloned() else {
      return;
    };
    let use_gro = link.meta().caps.contains(LinkCaps::GRO);
    let mmsg_batch = if use_gro {
      GRO_MMSG_BATCH
    } else {
      RX_MMSG_BATCH
    };
    let rx_mtu_cap = usize::from(link.meta().mtu).saturating_add(64);
    let alloc_rx_page = || {
      if use_gro {
        core
          .pool
          .take_for(GRO_RX_CAP)
          .unwrap_or_else(|| core.pool.take())
      } else if rx_mtu_cap > super::slab::SLAB_CAP {
        core
          .pool
          .take_for(rx_mtu_cap)
          .unwrap_or_else(|| core.pool.take())
      } else {
        core.pool.take()
      }
    };
    let mut use_mmsg = true;
    let mut rx_batch_page: Vec<SlabPage> = Vec::with_capacity(mmsg_batch);
    let mut out_arr = [RxMeta {
      len: 0,
      src: LinkAddr::unspec(LinkKind::UdpV4),
      gso_seg: 0,
      ecn: 0,
    }; RX_MMSG_BATCH];
    loop {
      let page = alloc_rx_page();
      let Some((res, mut page)) = ({
        let wait = core.stop.aborted();
        let mut fut = pin!(link.recv_meta_from(page));
        OrStop {
          wait,
          fut: fut.as_mut(),
        }
        .await
      }) else {
        break;
      };
      let RxMeta {
        len,
        src,
        gso_seg,
        ecn,
      } = match res {
        Ok(meta) => meta,
        Err(err) => {
          core.pool.put(page);
          let is_reliable = link.meta().caps.contains(LinkCaps::RELIABLE_STREAM);
          if core.stop.is_aborted() || is_fatal_rx_err(&err, is_reliable) {
            break;
          }
          let retry_now = matches!(
            err,
            LinkError::Io(ref io_err)
              if matches!(io_err.kind(), ErrorKind::Interrupted | ErrorKind::WouldBlock)
          );
          if !retry_now {
            sleep(Duration::from_millis(1)).await;
          }
          continue;
        }
      };
      page.truncate(len);
      let mut should_notify = {
        let mut inbox = core.inbox.borrow_mut();
        let was_empty = inbox.is_empty();
        inbox.push(InPkt {
          link_idx,
          src,
          gso_seg,
          ecn,
          page,
        });
        was_empty
      };
      let mut drained = 0usize;
      if use_mmsg {
        while drained < RX_DRAIN_MAX {
          let need = (RX_DRAIN_MAX - drained).min(mmsg_batch);
          while rx_batch_page.len() < need {
            let mut batch_page = alloc_rx_page();
            batch_page.prepare_for_rx();
            rx_batch_page.push(batch_page);
          }
          let mmsg_res = {
            let mut it = rx_batch_page.iter_mut();
            let mut slice_arr: [&mut [u8]; RX_MMSG_BATCH] =
              array::from_fn(|_| it.next().map_or(&mut [][..], SlabPage::as_mut_slice));
            link.try_recv_mmsg(&mut slice_arr[..need], &mut out_arr[..need])
          };
          match mmsg_res {
            Some(Ok(n)) => {
              let take = n.min(need);
              drained += take;
              let mut inbox = core.inbox.borrow_mut();
              should_notify |= inbox.is_empty();
              for (mut extra_page, meta) in rx_batch_page.drain(..take).zip(&out_arr[..take]) {
                extra_page.truncate(meta.len);
                inbox.push(InPkt {
                  link_idx,
                  src: meta.src,
                  gso_seg: meta.gso_seg,
                  ecn: meta.ecn,
                  page: extra_page,
                });
              }
              drop(inbox);
              // Leave unused pre-prepared pages in `rx_batch_page` across
              // wakeups so we avoid resetting and re-zeroing slab bytes
              // for slots the kernel did not touch.
              if take < need {
                break;
              }
            }
            None => {
              use_mmsg = false;
              rx_batch_page.clear();
              break;
            }
            Some(Err(_)) => {
              break;
            }
          }
        }
      }
      if !use_mmsg {
        while drained < RX_DRAIN_MAX {
          let mut extra_page = alloc_rx_page();
          extra_page.prepare_for_rx();
          let Some(Ok((n, extra_src))) = link.try_recv_from(extra_page.as_mut_slice()) else {
            core.pool.put(extra_page);
            break;
          };
          extra_page.truncate(n);
          let mut inbox = core.inbox.borrow_mut();
          should_notify |= inbox.is_empty();
          inbox.push(InPkt {
            link_idx,
            src: extra_src,
            gso_seg: 0,
            ecn: 0,
            page: extra_page,
          });
          drained += 1;
        }
      }
      if should_notify {
        core.local_notify.notify_one();
      }
    }
  })
  .detach();
}

/// Spawns N RX tasks plus the pacing driver on the current `qio` runtime.
pub(crate) fn spawn_task_li<L: AsyncLink<SlabPage> + 'static>(core: Rc<Core<L>>, sig_rx: SigRx) {
  let link_cnt = core.link_li.borrow().len();
  for link_idx in 0..link_cnt {
    spawn_rx_task(Rc::clone(&core), link_idx);
  }
  spawn_local(async move {
    let mut burst_round = 0u16;
    let mut now = Instant::now();
    loop {
      // Drain pre-drive cross-core wakeups before inbox/command handling so wakeups
      // arriving during async `send_to` stay armed for the next wait.
      while sig_rx.try_recv().is_ok() {}
      let (alive, did_tx) = core.drive(&core, now);
      if !alive {
        core.stop.abort();
        for reply in core.close_waiter_li.borrow_mut().drain(..) {
          let _ = reply.send(());
        }
        break;
      }
      if !core.inbox.borrow().is_empty() {
        burst_round += 1;
        if burst_round >= BURST_ROUND_MAX {
          burst_round = 0;
          yield_now().await;
        }
        now = Instant::now();
        continue;
      }
      if did_tx {
        now = Instant::now();
      }
      if core.pending_chunk.borrow().is_some() && !core.chunk_tx.is_full() {
        core.deliver_chunk_li();
      }
      // Retry immediately if the shard channel opened a slot after `drive()`; when
      // full, `MpShardHandle::{recv, try_recv}` wakes `sig_tx` on consumer drain.
      let horizon = if core.pending_chunk.borrow().is_some() && !core.chunk_tx.is_full() {
        now + SPIN_FLOOR
      } else {
        now + TICK_MAX
      };
      let deadline = core
        .session
        .borrow()
        .next_timer(now)
        .map_or(horizon, |at| at.min(horizon));
      let effective = if deadline <= now {
        if did_tx {
          burst_round = 0;
          yield_now().await;
          now = Instant::now();
          continue;
        }
        now + SPIN_FLOOR
      } else {
        deadline
      };
      let before = now;
      let _ = timeout_at(
        effective,
        select2(core.local_notify.notified(), sig_rx.recv()),
      )
      .await;
      let after = Instant::now();
      if after.saturating_duration_since(before) < Duration::from_micros(50) {
        burst_round += 1;
        if burst_round >= BURST_ROUND_MAX {
          burst_round = 0;
          yield_now().await;
          now = Instant::now();
          continue;
        }
      } else {
        burst_round = 0;
      }
      now = after;
    }
  })
  .detach();
}
