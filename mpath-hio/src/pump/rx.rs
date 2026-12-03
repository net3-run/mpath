use std::{array, future::Future, mem, pin::pin, time::Duration};

use bytes::BytesMut;
use hio::{Either, select, time::sleep, yield_now};
use mpath_link::{AsyncLink, Error as LinkError, LinkCaps, LinkMeta, RxMeta};

use super::{
  GRO_MMSG_BATCH, GRO_RX_CAP, RX_ARENA_CAP, RX_DRAIN_MAX, RX_MMSG_BATCH, is_fatal_rx_err,
  is_rx_retry_now,
};
use crate::slab::{LocalSlabPool, SLAB_CAP, SlabPage};

const RX_BURST_MAX: u16 = 4;

/// Reorders `page_li` so surviving batch slots sit in `0..meta_li.len()` without
/// copying payload bytes. Requires strictly increasing `buf_idx` when non-zero.
#[inline]
fn reorder_by_buf_idx<T>(page_li: &mut [T], meta_li: &[RxMeta]) {
  for (kept, meta) in meta_li.iter().enumerate() {
    let buf_idx = usize::from(meta.buf_idx);
    if buf_idx > kept && buf_idx < page_li.len() {
      page_li.swap(kept, buf_idx);
    }
  }
}

/// Reusable `BytesMut` receive pages for zero-copy datagram draining.
struct BytesRxDrainBuf {
  use_gro: bool,
  page_cap: usize,
  rx_mtu_cap: usize,
  mmsg_batch: usize,
  use_mmsg: bool,
  page_li: Vec<BytesMut>,
}

impl BytesRxDrainBuf {
  fn new(meta: &LinkMeta, extra_hdr: usize) -> Self {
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
      page_li: Vec::new(),
    }
  }

  fn new_page(cap: usize) -> BytesMut {
    let mut page = BytesMut::with_capacity(cap);
    page.resize(cap, 0);
    page
  }

  /// Capacity for a first-completion `BytesMut` page.
  fn page_cap(&self) -> usize {
    self.page_cap
  }

  /// Minimum capacity that avoids truncating the next first completion.
  fn recv_cap(&self) -> usize {
    if self.use_gro {
      self.page_cap
    } else {
      self.rx_mtu_cap
    }
  }

  fn ensure_page_li(&mut self, need: usize) {
    let required = self.rx_mtu_cap;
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
  fn drain_after_first<L: AsyncLink<SlabPage>>(
    &mut self,
    link: &L,
    meta_arr: &mut [RxMeta; RX_MMSG_BATCH],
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
      self.ensure_page_li(need);
      let mmsg_res = {
        let mut slice_arr: [&mut [u8]; RX_MMSG_BATCH] = array::from_fn(|_| &mut [][..]);
        for (dst, page) in slice_arr[..need].iter_mut().zip(&mut self.page_li[..need]) {
          *dst = page.as_mut();
        }
        link.try_recv_mmsg(&mut slice_arr[..need], &mut meta_arr[..need])
      };
      match mmsg_res {
        Some(Ok(n)) => {
          let take = n.min(need);
          drained += take;
          reorder_by_buf_idx(&mut self.page_li, &meta_arr[..take]);
          for (page, &meta) in self.page_li[..take].iter_mut().zip(&meta_arr[..take]) {
            let len = meta.len.min(page.len());
            let packet = page.split_to(len);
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
          self.page_li = Vec::new();
          return None;
        }
        Some(Err(_)) => break,
      }
    }
    Some(drained)
  }
}

/// Outcome of one zero-copy receive step.
enum BytesRxStep {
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
async fn recv_bytes_step<L, S, F>(
  link: &L,
  stop: S,
  drain: &mut BytesRxDrainBuf,
  meta_arr: &mut [RxMeta; RX_MMSG_BATCH],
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
      match drain.drain_after_first(link, meta_arr, &mut on_pkt) {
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

/// Reusable non-blocking `recvmmsg` / `try_recv_from` drain helper shared across
/// per-connection and multiplexed RX tasks.
struct RxDrainBuf {
  use_gro: bool,
  rx_mtu_cap: usize,
  mmsg_batch: usize,
  use_mmsg: bool,
  page_li: Vec<SlabPage>,
}

impl RxDrainBuf {
  /// Builds an RX drain buffer sized for `meta` plus `extra_hdr` framing bytes.
  fn new(meta: &LinkMeta, extra_hdr: usize) -> Self {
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
      page_li: Vec::new(),
    }
  }

  /// Allocates one page sized for `UDP_GRO` or the link's configured MTU.
  fn alloc_page(&self, pool: &LocalSlabPool) -> SlabPage {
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
  fn drain_after_first<L: AsyncLink<SlabPage>>(
    &mut self,
    link: &L,
    pool: &LocalSlabPool,
    meta_arr: &mut [RxMeta; RX_MMSG_BATCH],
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
          let mut slice_arr: [&mut [u8]; RX_MMSG_BATCH] = array::from_fn(|_| &mut [][..]);
          for (dst, page) in slice_arr[..need].iter_mut().zip(&mut self.page_li[..need]) {
            *dst = page.as_mut_slice();
          }
          link.try_recv_mmsg(&mut slice_arr[..need], &mut meta_arr[..need])
        };
        match mmsg_res {
          Some(Ok(n)) => {
            let take = n.min(need);
            drained += take;
            reorder_by_buf_idx(&mut self.page_li, &meta_arr[..take]);
            for (mut page, &meta) in self.page_li.drain(..take).zip(&meta_arr[..take]) {
              page.truncate(meta.len);
              on_pkt(page, meta);
            }
            if take < need {
              break;
            }
          }
          None => {
            self.use_mmsg = false;
            self.page_li = Vec::new();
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
        break;
      };
      page.truncate(n);
      on_pkt(page, RxMeta::plain(n, src, 0, 0));
      drained += 1;
    }
  }
}

/// Reactor callback sink driven by [`run_dgram_rx_loop`].
pub(crate) trait DgramRxHandler {
  fn should_stop(&self) -> bool;
  fn on_bytes(&mut self, buf: BytesMut, meta: RxMeta);
  fn on_page(&mut self, page: SlabPage, meta: RxMeta);
  fn on_wake(&mut self);
  fn on_fatal(&mut self);
}

/// Shared datagram/stream RX ladder across single-connection and mux reactors.
///
/// Sockets advertising [`LinkCaps::GRO`] route directly through pooled `SlabPage`
/// arenas (`RxDrainBuf`) instead of `BytesMut`, avoiding 64 KiB heap zero-fills.
pub(crate) async fn run_dgram_rx_loop<L, F>(
  link: &L,
  pool: &LocalSlabPool,
  stop: F,
  extra_hdr: usize,
  handler: &mut impl DgramRxHandler,
) where
  L: AsyncLink<SlabPage>,
  F: Future<Output = ()>,
{
  let mut stop_fut = pin!(stop);
  let meta = link.meta();
  let is_reliable = meta.caps.contains(LinkCaps::RELIABLE_STREAM);
  let use_gro = meta.caps.contains(LinkCaps::GRO);
  let mut rx_buf = RxDrainBuf::new(meta, extra_hdr);
  let mut bytes_buf = BytesRxDrainBuf::new(meta, extra_hdr);
  let mut meta_arr = [RxMeta::DEFAULT; RX_MMSG_BATCH];
  let mut batch_ok = !use_gro && meta.caps.contains(LinkCaps::BATCH_RECV);
  let mut bytes_ok = !use_gro;
  let mut first_page = BytesMut::new();
  let mut burst_round = 0u16;

  loop {
    if handler.should_stop() {
      break;
    }
    if batch_ok {
      match bytes_buf.drain_after_first(link, &mut meta_arr, |buf, rx_meta| {
        handler.on_bytes(buf, rx_meta)
      }) {
        Some(n) if n > 0 => {
          handler.on_wake();
          if n >= RX_DRAIN_MAX || burst_round >= RX_BURST_MAX {
            burst_round = 0;
            if matches!(
              select(stop_fut.as_mut(), yield_now()).await,
              Either::Left(())
            ) {
              break;
            }
          } else {
            burst_round += 1;
          }
          continue;
        }
        Some(_) => {}
        None => {
          batch_ok = false;
        }
      }
    }
    burst_round = 0;
    if bytes_ok {
      let step = recv_bytes_step(
        link,
        stop_fut.as_mut(),
        &mut bytes_buf,
        &mut meta_arr,
        &mut first_page,
        |buf, rx_meta| handler.on_bytes(buf, rx_meta),
      )
      .await;
      match step {
        BytesRxStep::Filled => {
          handler.on_wake();
          continue;
        }
        BytesRxStep::BatchUnsupported => {
          batch_ok = false;
          handler.on_wake();
          continue;
        }
        BytesRxStep::Unsupported => {
          bytes_ok = false;
        }
        BytesRxStep::Stopped => break,
        BytesRxStep::Failed(err) => {
          if handler.should_stop() {
            break;
          }
          if is_fatal_rx_err(&err, is_reliable) {
            handler.on_fatal();
            break;
          }
          if !is_rx_retry_now(&err) {
            let _ = select(stop_fut.as_mut(), sleep(Duration::from_millis(1))).await;
          }
          continue;
        }
      }
    }
    let page = rx_buf.alloc_page(pool);
    let Either::Right((res, mut page)) = select(stop_fut.as_mut(), link.recv_meta_from(page)).await
    else {
      break;
    };
    let rx_meta = match res {
      Ok(rx_meta) => rx_meta,
      Err(err) => {
        drop(page);
        if handler.should_stop() {
          break;
        }
        if is_fatal_rx_err(&err, is_reliable) {
          handler.on_fatal();
          break;
        }
        if !is_rx_retry_now(&err) {
          let _ = select(stop_fut.as_mut(), sleep(Duration::from_millis(1))).await;
        }
        continue;
      }
    };
    page.truncate(rx_meta.len);
    handler.on_page(page, rx_meta);
    if batch_ok {
      let drained = bytes_buf.drain_after_first(link, &mut meta_arr, |buf, extra_meta| {
        handler.on_bytes(buf, extra_meta);
      });
      if drained.is_none() {
        batch_ok = false;
      }
    }
    if !batch_ok {
      rx_buf.drain_after_first(link, pool, &mut meta_arr, |extra_page, extra_meta| {
        handler.on_page(extra_page, extra_meta);
      });
    }
    handler.on_wake();
  }
}
