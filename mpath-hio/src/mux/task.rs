use std::{pin::pin, rc::Rc, time::Instant};

use bytes::BytesMut;
use hio::{Either, select, spawn_local, time::timeout_at, yield_now};
use mpath_link::{LinkId, RxMeta};
use mpath_obfs::OBFS_HDR_LEN;

use super::{
  MUX_BURST_ROUND_MAX, MUX_SIG_CAP, MUX_SPIN_FLOOR, attach::handle_mux_tcp_conn, inner::MuxInner,
};
use crate::{
  pump::{DgramRxHandler, run_dgram_rx_loop},
  shard::SigRx,
  slab::SlabPage,
  udp::HioUdpLink,
};

struct MuxUdpHandler {
  inner: Rc<MuxInner>,
  link: Rc<HioUdpLink>,
  udp_idx: usize,
  woke: bool,
}

impl DgramRxHandler for MuxUdpHandler {
  fn should_stop(&self) -> bool {
    self.inner.stop.is_aborted()
  }

  fn on_bytes(&mut self, buf: BytesMut, meta: RxMeta) {
    self.woke = true;
    self
      .inner
      .handle_inbound_udp_bytes(self.udp_idx, meta, buf, Instant::now());
  }

  fn on_page(&mut self, page: SlabPage, meta: RxMeta) {
    self.woke = true;
    self
      .inner
      .handle_inbound_udp(self.udp_idx, meta, page, Instant::now());
  }

  fn on_wake(&mut self) {
    if self.woke {
      self.woke = false;
      self.inner.wake();
    }
  }

  fn on_fatal(&mut self) {
    self.inner.mark_udp_link_lost(&self.link);
  }
}

pub(super) fn spawn_mux_task_li(inner: Rc<MuxInner>, mut wake_rx: SigRx) {
  for (udp_idx, link) in inner.udp_li.iter().enumerate() {
    let inner_c = Rc::clone(&inner);
    let link_c = Rc::clone(link);
    spawn_local(async move {
      let pool_inner = Rc::clone(&inner_c);
      let mut handler = MuxUdpHandler {
        inner: Rc::clone(&inner_c),
        link: Rc::clone(&link_c),
        udp_idx,
        woke: false,
      };
      let stop = inner_c.stop.aborted();
      run_dgram_rx_loop(
        link_c.as_ref(),
        &pool_inner.pool,
        stop,
        OBFS_HDR_LEN,
        &mut handler,
      )
      .await;
    })
    .detach();
  }

  for listener in &inner.tcp_listener_li {
    let inner_c = Rc::clone(&inner);
    let listener_c = Rc::clone(listener);
    spawn_local(async move {
      let mut stop_fut = pin!(inner_c.stop.aborted());
      let mut next_id = 1u32;
      loop {
        let accept_fut = listener_c.accept(LinkId(next_id));
        let link = match select(stop_fut.as_mut(), accept_fut).await {
          Either::Left(()) => break,
          Either::Right(Ok(l)) => l,
          Either::Right(Err(_)) => break,
        };
        next_id = next_id.wrapping_add(1);
        let inner_conn = Rc::clone(&inner_c);
        spawn_local(async move {
          handle_mux_tcp_conn(inner_conn, link).await;
        })
        .detach();
      }
    })
    .detach();
  }

  spawn_local(async move {
    let mut stop_fut = pin!(inner.stop.aborted());
    let mut burst_round = 0u16;
    let mut now = Instant::now();
    loop {
      if inner.stop.is_aborted() {
        break;
      }
      let saturated = wake_rx.len() >= MUX_SIG_CAP - 64;
      let mut drained = 0usize;
      while drained < MUX_SIG_CAP
        && let Ok(sid) = wake_rx.try_recv()
      {
        inner.mark_dirty(sid);
        drained += 1;
      }
      if saturated || drained >= MUX_SIG_CAP / 2 {
        inner.mark_all_dirty();
      }
      let (_, want_yield) = MuxInner::drive_dirty(&inner, now);
      if !inner.dirty_q.borrow().is_empty() {
        if want_yield || burst_round >= MUX_BURST_ROUND_MAX {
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
        now = Instant::now();
        continue;
      }
      burst_round = 0;
      let wake_outcome = match inner.next_timer_deadline() {
        Some(dl) => {
          let wait_fut = timeout_at(
            dl.max(now + MUX_SPIN_FLOOR),
            select(inner.local_notify.notified(), wake_rx.recv()),
          );
          match select(stop_fut.as_mut(), wait_fut).await {
            Either::Left(()) => break,
            Either::Right(Ok(sel)) => Some(sel),
            Either::Right(Err(_)) => None,
          }
        }
        None => {
          match select(
            stop_fut.as_mut(),
            select(inner.local_notify.notified(), wake_rx.recv()),
          )
          .await
          {
            Either::Left(()) => break,
            Either::Right(sel) => Some(sel),
          }
        }
      };
      if let Some(Either::Right(Ok(sid))) = wake_outcome {
        inner.mark_dirty(sid);
      }
      now = Instant::now();
    }
    let leftover: Vec<_> = inner
      .entry_map
      .borrow_mut()
      .drain()
      .map(|(_, e)| e)
      .collect();
    for entry in leftover {
      inner.cleanup_entry(entry, true);
    }
  })
  .detach();
}
