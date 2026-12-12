use std::{
  rc::Rc,
  time::{Duration, Instant},
};

use bytes::BytesMut;
use hio::{
  Either, chan::TryRecvErr, select, spawn_local, sync::AbortSource, time::timeout_at, yield_now,
};
use mpath_link::{AsyncLink, RxMeta};

use super::{BURST_ROUND_MAX, Core, DISCONNECT_DRAIN_MAX, InBuf, InPkt, SPIN_FLOOR};
use crate::{
  pump::{DgramRxHandler, run_dgram_rx_loop},
  shard::SigRx,
  slab::SlabPage,
};

struct RxTaskGuard<L: AsyncLink<SlabPage>>(Rc<Core<L>>);

impl<L: AsyncLink<SlabPage>> Drop for RxTaskGuard<L> {
  fn drop(&mut self) {
    let left = self.0.rx_live.get().saturating_sub(1);
    self.0.rx_live.set(left);
    if left == 0 && self.0.tx_live.get() == 0 {
      self.0.task_done.notify_waiter_li();
    }
  }
}

struct CoreRxHandler<L: AsyncLink<SlabPage>> {
  core: Rc<Core<L>>,
  link_idx: usize,
  link_epoch: u64,
  link_stop: Rc<AbortSource>,
  should_notify: bool,
}

impl<L: AsyncLink<SlabPage>> CoreRxHandler<L> {
  #[inline]
  fn push_pkt(&mut self, buf: InBuf, meta: RxMeta) {
    let mut inbox = self.core.inbox.borrow_mut();
    let was_empty = inbox.is_empty();
    inbox.push(InPkt {
      link_idx: self.link_idx,
      link_gen: self.link_epoch,
      src: meta.src,
      gso_seg: meta.gso_seg,
      ecn: meta.ecn,
      head: meta.head,
      buf,
    });
    self.should_notify |= was_empty;
  }
}

impl<L: AsyncLink<SlabPage> + 'static> DgramRxHandler for CoreRxHandler<L> {
  fn should_stop(&self) -> bool {
    self.core.stop.is_aborted() || self.link_stop.is_aborted()
  }

  fn on_bytes(&mut self, buf: BytesMut, meta: RxMeta) {
    self.push_pkt(InBuf::Bytes(buf.freeze()), meta);
  }

  fn on_page(&mut self, page: SlabPage, meta: RxMeta) {
    self.push_pkt(InBuf::Page(page), meta);
  }

  fn on_wake(&mut self) {
    if self.should_notify {
      self.should_notify = false;
      self.core.local_notify.notify_one();
    }
  }

  fn on_fatal(&mut self) {
    self.core.mark_link_path_lost(self.link_idx);
  }
}

/// Spawns one RX loop task for `core.link_li[link_idx]` on the current `hio` runtime.
pub(super) fn spawn_rx_task<L: AsyncLink<SlabPage> + 'static>(core: Rc<Core<L>>, link_idx: usize) {
  let Some((link, link_stop, link_epoch)) = core
    .link_li
    .borrow()
    .get(link_idx)
    .and_then(Option::as_ref)
    .map(|s| (Rc::clone(&s.link), Rc::clone(&s.stop), s.epoch))
  else {
    return;
  };
  core.rx_live.set(core.rx_live.get() + 1);
  spawn_local(async move {
    let _rx_guard = RxTaskGuard(Rc::clone(&core));
    let pool_core = Rc::clone(&core);
    let mut handler = CoreRxHandler {
      core: Rc::clone(&core),
      link_idx,
      link_epoch,
      link_stop: Rc::clone(&link_stop),
      should_notify: false,
    };
    let stop = async {
      select(core.stop.aborted(), link_stop.aborted()).await;
    };
    run_dgram_rx_loop(link.as_ref(), &pool_core.pool, stop, 0, &mut handler).await;
  })
  .detach();
}

/// Spawns N RX tasks plus the exact-deadline pacing driver on the current `hio` runtime.
pub(crate) fn spawn_task_li<L: AsyncLink<SlabPage> + 'static>(
  core: Rc<Core<L>>,
  mut sig_rx: SigRx,
) {
  let link_cnt = core.link_li.borrow().len();
  for link_idx in 0..link_cnt {
    spawn_rx_task(Rc::clone(&core), link_idx);
  }
  spawn_local(async move {
    let mut burst_round = 0u16;
    let mut sig_closed = false;
    let mut now = Instant::now();
    loop {
      if !sig_closed {
        loop {
          match sig_rx.try_recv() {
            Ok(_) => {}
            Err(TryRecvErr::Empty) => break,
            Err(TryRecvErr::Closed) => {
              sig_closed = true;
              break;
            }
          }
        }
      }
      let (alive, did_tx) = core.drive(&core, now);
      if !alive {
        core.stop.abort();
        for slot in core.link_li.borrow_mut().drain(..).flatten() {
          slot.stop.abort();
        }
        core.inbox.borrow_mut().clear();
        core.tx.borrow_mut().drain_all();
        core.io.borrow_mut().drain_and_drop_cmd();
        let _ = timeout_at(Instant::now() + DISCONNECT_DRAIN_MAX, async {
          while core.rx_live.get() > 0 || core.tx_live.get() > 0 {
            core.task_done.notified().await;
          }
        })
        .await;
        // Let the runtime flush descriptor drops released on task teardown.
        yield_now().await;
        let _ = core.close_tx.borrow_mut().take();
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
      {
        let mut io = core.io.borrow_mut();
        if io.pending_chunk.is_some() && !io.chunk_tx.is_full() {
          io.deliver_chunk_li();
        }
      }
      let deadline = {
        let io = core.io.borrow();
        let mut dl = io.next_deadline(now);
        if io.pending_chunk.is_some() && !io.chunk_tx.is_full() {
          let retry = now + SPIN_FLOOR;
          dl = Some(dl.map_or(retry, |cur| cur.min(retry)));
        }
        dl
      };
      if deadline.is_some_and(|dl| dl <= now) && did_tx {
        burst_round = 0;
        yield_now().await;
        now = Instant::now();
        continue;
      }
      let before = now;
      if let Some(dl) = deadline {
        let effective = dl.max(now + SPIN_FLOOR);
        if sig_closed {
          let _ = timeout_at(effective, core.local_notify.notified()).await;
        } else if let Ok(Either::Right(Err(_))) = timeout_at(
          effective,
          select(core.local_notify.notified(), sig_rx.recv()),
        )
        .await
        {
          sig_closed = true;
        }
      } else if sig_closed {
        core.local_notify.notified().await;
      } else if matches!(
        select(core.local_notify.notified(), sig_rx.recv()).await,
        Either::Right(Err(_))
      ) {
        sig_closed = true;
      }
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
