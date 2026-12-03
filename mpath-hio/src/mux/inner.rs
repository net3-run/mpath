use std::{
  cell::{Cell, RefCell},
  collections::VecDeque,
  mem,
  pin::pin,
  rc::Rc,
  time::Instant,
};

use bytes::BytesMut;
use hio::{
  Either, select, spawn_local,
  sync::{AbortSource, Notify},
};
use ihash::HashMap;
use mpath_core::wire::CloseReason;
use mpath_obfs::OBFS_HDR_LEN;

use super::{
  MUX_CLOSE_FLUSH_MAX, MUX_DISCONNECT_DRAIN_MAX, MUX_PUB_INTERVAL, MUX_SHRINK_INTERVAL,
  MUX_SPIN_FLOOR,
  entry::{MuxEntry, MuxTarget, ObfsMuxTxSink},
  wheel::MuxTimerWheel,
};
use crate::{
  pump::{TxProgress, flush_queue_async, flush_queue_sync},
  shard::SigTx,
  slab::LocalSlabPool,
  tcp::TcpListener,
  udp::HioUdpLink,
};

pub(super) struct MuxInner {
  pub udp_li: Vec<Rc<HioUdpLink>>,
  pub tcp_listener_li: Vec<Rc<TcpListener>>,
  pub pool: LocalSlabPool,
  pub entry_map: RefCell<HashMap<u64, MuxEntry>>,
  pub dirty_q: RefCell<VecDeque<u64>>,
  pub timer_wheel: RefCell<MuxTimerWheel>,
  pub expired_scratch: RefCell<Vec<u64>>,
  pub rx_arena: RefCell<BytesMut>,
  pub wake_tx: SigTx,
  pub local_notify: Notify,
  pub stop: AbortSource,
  pub base: Instant,
  pub last_shrink: Cell<Instant>,
}

impl MuxInner {
  pub fn wake(&self) {
    self.local_notify.notify_one();
  }

  /// Marks every session path riding `link` lost after a fatal UDP RX error.
  pub fn mark_udp_link_lost(&self, link: &Rc<HioUdpLink>) {
    let now = Instant::now();
    let mut map = self.entry_map.borrow_mut();
    for (&sid, entry) in map.iter_mut() {
      let mut lost = false;
      for path_id in 0..entry.bind_li.len() {
        let matches = matches!(
          &entry.bind_li[path_id].0,
          MuxTarget::Udp { link: bound } if Rc::ptr_eq(bound, link)
        );
        if matches {
          entry.io.session.on_path_lost(path_id, now);
          entry.tx.retire_path(path_id);
          entry.set_attached_stop(path_id, None);
          entry.udp_path_map.retain(|_, &mut pid| pid != path_id);
          lost = true;
        }
      }
      if lost {
        Self::enqueue_dirty_locked(sid, entry, &self.dirty_q);
      }
    }
  }

  #[inline]
  pub fn enqueue_dirty_locked(sid: u64, entry: &mut MuxEntry, dirty_q: &RefCell<VecDeque<u64>>) {
    if !entry.dirty {
      entry.dirty = true;
      dirty_q.borrow_mut().push_back(sid);
    }
  }

  pub fn mark_dirty(&self, sid: u64) {
    if let Some(entry) = self.entry_map.borrow_mut().get_mut(&sid) {
      Self::enqueue_dirty_locked(sid, entry, &self.dirty_q);
    }
  }

  pub fn mark_all_dirty(&self) {
    let mut map = self.entry_map.borrow_mut();
    for (&sid, entry) in map.iter_mut() {
      Self::enqueue_dirty_locked(sid, entry, &self.dirty_q);
    }
  }

  pub fn pop_expired_timer_li(&self, now: Instant) {
    let mut expired = self.expired_scratch.borrow_mut();
    self.timer_wheel.borrow_mut().pop_expired(now, &mut expired);
    if expired.is_empty() {
      return;
    }
    let mut map = self.entry_map.borrow_mut();
    for sid in expired.drain(..) {
      if let Some(entry) = map.get_mut(&sid) {
        Self::enqueue_dirty_locked(sid, entry, &self.dirty_q);
      }
    }
  }

  pub fn next_timer_deadline(&self) -> Option<Instant> {
    self.timer_wheel.borrow_mut().next_deadline()
  }

  fn dispatch_entry_tx(inner: &Rc<Self>, sid: u64, entry: &mut MuxEntry, now: Instant) {
    let path_cnt = entry.bind_li.len().min(entry.tx.bucket_li.len());
    entry.tx.ensure_path(path_cnt.saturating_sub(1));
    for path_id in 0..path_cnt {
      if entry.tx.bucket_li[path_id].is_empty() || entry.tx.busy_li[path_id] {
        continue;
      }
      let Some((target, remote)) = entry.bind_li.get(path_id).cloned() else {
        entry.tx.drain_bucket(path_id);
        continue;
      };
      if let MuxTarget::Udp { ref link } = target {
        let mut emsg = false;
        let progress = flush_queue_sync(
          link.as_ref(),
          remote,
          &mut entry.tx.bucket_li[path_id],
          |pkt_len| {
            emsg = true;
            entry
              .io
              .session
              .on_path_emsgsize(path_id, pkt_len.saturating_sub(OBFS_HDR_LEN), now);
          },
        );
        if emsg {
          Self::enqueue_dirty_locked(sid, entry, &inner.dirty_q);
        }
        match progress {
          TxProgress::Drained => continue,
          TxProgress::Fatal => {
            entry.tx.retire_path(path_id);
            entry.io.session.on_path_lost(path_id, Instant::now());
            Self::enqueue_dirty_locked(sid, entry, &inner.dirty_q);
            continue;
          }
          TxProgress::Blocked => {}
        }
      }
      entry.tx.busy_li[path_id] = true;
      let path_gen = entry.tx.gen_li[path_id];
      let inner_c = Rc::clone(inner);
      let sess_stop = Rc::clone(&entry.session_stop);
      spawn_local(async move {
        let mut stop_fut = pin!(inner_c.stop.aborted());
        let mut sess_stop_fut = pin!(sess_stop.aborted());
        'tx_loop: loop {
          let mut queue = {
            let mut map = inner_c.entry_map.borrow_mut();
            let Some(e) = map.get_mut(&sid) else {
              break;
            };
            if e.tx.gen_li.get(path_id).copied() != Some(path_gen) {
              break;
            }
            e.tx
              .bucket_li
              .get_mut(path_id)
              .map(mem::take)
              .unwrap_or_default()
          };
          if queue.is_empty() {
            break;
          }
          let flush_res = match &target {
            MuxTarget::Udp { link } => {
              let flush_fut = flush_queue_async(link.as_ref(), remote, &mut queue, |pkt_len| {
                if let Some(e) = inner_c.entry_map.borrow_mut().get_mut(&sid)
                  && e.tx.gen_li.get(path_id).copied() == Some(path_gen)
                {
                  e.io.session.on_path_emsgsize(
                    path_id,
                    pkt_len.saturating_sub(OBFS_HDR_LEN),
                    Instant::now(),
                  );
                  MuxInner::enqueue_dirty_locked(sid, e, &inner_c.dirty_q);
                  inner_c.wake();
                }
              });
              select(stop_fut.as_mut(), select(sess_stop_fut.as_mut(), flush_fut)).await
            }
            MuxTarget::Tcp { link } => {
              let flush_fut = flush_queue_async(link.as_ref(), remote, &mut queue, |_| {});
              select(stop_fut.as_mut(), select(sess_stop_fut.as_mut(), flush_fut)).await
            }
          };
          match flush_res {
            Either::Left(()) | Either::Right(Either::Left(())) => {
              break 'tx_loop;
            }
            Either::Right(Either::Right(true)) => {
              if let Some(e) = inner_c.entry_map.borrow_mut().get_mut(&sid)
                && e.tx.gen_li.get(path_id).copied() == Some(path_gen)
              {
                e.tx.retire_path(path_id);
                e.io.session.on_path_lost(path_id, Instant::now());
                MuxInner::enqueue_dirty_locked(sid, e, &inner_c.dirty_q);
              }
              inner_c.wake();
              break 'tx_loop;
            }
            Either::Right(Either::Right(false)) => {}
          }
        }
        if let Some(e) = inner_c.entry_map.borrow_mut().get_mut(&sid)
          && e.tx.gen_li.get(path_id).copied() == Some(path_gen)
        {
          if let Some(busy) = e.tx.busy_li.get_mut(path_id) {
            *busy = false;
          }
          MuxInner::enqueue_dirty_locked(sid, e, &inner_c.dirty_q);
        }
        inner_c.wake();
      })
      .detach();
    }
  }

  pub fn cleanup_entry(&self, mut entry: MuxEntry, notify_view: bool) {
    self.timer_wheel.borrow_mut().free_slot(entry.timer_slot);
    entry.io.drain_and_drop_cmd();
    drop(entry.close_tx);
    if notify_view {
      entry.io.view.state.set(2);
      entry.io.view.state_notify.notify_waiter_li();
    }
    entry.session_stop.abort();
    for stop in entry.attached_stop_li.drain(..).flatten() {
      stop.abort();
    }
    entry.tx.drain_all();
  }

  /// Drives one dirty session and returns `(did_tx, want_yield)`.
  fn drive_one(inner: &Rc<Self>, sid: u64, now: Instant) -> (bool, bool) {
    let mut map = inner.entry_map.borrow_mut();
    let Some(entry) = map.get_mut(&sid) else {
      return (false, false);
    };
    entry.dirty = false;
    entry
      .io
      .apply_cmd_li(now, MUX_DISCONNECT_DRAIN_MAX, MUX_CLOSE_FLUSH_MAX);
    entry.io.maybe_close(now);
    entry.io.deliver_dgram_li();
    entry.io.deliver_chunk_li();

    let mut sink = ObfsMuxTxSink {
      pool: &inner.pool,
      key: &entry.key,
      tx_ctr: &mut entry.tx_ctr,
      tx: &mut entry.tx,
      bind_li: &entry.bind_li,
      staged: None,
      did_tx: false,
      exhausted: false,
    };
    entry.io.session.poll_transmit_into(now, &mut sink);
    let did_tx = sink.did_tx;
    let exhausted = sink.exhausted;
    drop(sink);
    if exhausted {
      log::error!("mux session {sid} nonce space exhausted; closing");
      entry.io.session.close(CloseReason::Shutdown, now);
    }
    if did_tx {
      Self::dispatch_entry_tx(inner, sid, entry, now);
    }

    entry.io.publish_view(now, MUX_PUB_INTERVAL);

    let tx_idle = entry.tx.is_idle();
    let ready_close = entry
      .io
      .close_drain_done(now, tx_idle, MUX_DISCONNECT_DRAIN_MAX);
    if ready_close {
      if let Some(removed) = map.remove(&sid) {
        inner.cleanup_entry(removed, false);
      }
      return (did_tx, false);
    }

    let mut desired = entry.io.next_deadline(now);
    if entry.io.pending_chunk.is_some() && !entry.io.chunk_tx.is_full() {
      // A full `chunk_tx` deferred a decoded chunk; retry delivery immediately,
      // falling back to a spin timer only if it refills.
      entry.io.deliver_chunk_li();
      if entry.io.pending_chunk.is_some() {
        let retry = now + MUX_SPIN_FLOOR;
        desired = Some(desired.map_or(retry, |cur| cur.min(retry)));
      }
    }

    if desired.is_some_and(|t| t <= now) {
      if did_tx {
        Self::enqueue_dirty_locked(sid, entry, &inner.dirty_q);
        inner
          .timer_wheel
          .borrow_mut()
          .upsert(entry.timer_slot, None, now);
        return (true, true);
      }
      inner
        .timer_wheel
        .borrow_mut()
        .upsert(entry.timer_slot, Some(now + MUX_SPIN_FLOOR), now);
    } else {
      inner
        .timer_wheel
        .borrow_mut()
        .upsert(entry.timer_slot, desired, now);
    }
    (did_tx, false)
  }

  /// Processes expired timers and queued dirty sessions in O(dirty + expired);
  /// returns `(did_any_tx, want_yield)`.
  pub fn drive_dirty(inner: &Rc<Self>, now: Instant) -> (bool, bool) {
    inner.pop_expired_timer_li(now);
    let batch_cnt = inner.dirty_q.borrow().len();
    let mut did_any_tx = false;
    let mut want_yield = false;
    for _ in 0..batch_cnt {
      let Some(sid) = inner.dirty_q.borrow_mut().pop_front() else {
        break;
      };
      let (did_tx, yield_req) = Self::drive_one(inner, sid, now);
      did_any_tx |= did_tx;
      want_yield |= yield_req;
    }
    let is_empty = inner.entry_map.borrow().is_empty();
    if (is_empty && batch_cnt > 0)
      || now.saturating_duration_since(inner.last_shrink.get()) >= MUX_SHRINK_INTERVAL
    {
      inner.last_shrink.set(now);
      let now_ns = now.saturating_duration_since(inner.base).as_nanos() as u64;
      let _ = inner.pool.trim_idle_rss(now_ns);
    }
    (did_any_tx, want_yield)
  }
}
