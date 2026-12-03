use std::{mem, pin::pin, rc::Rc, time::Instant};

use bytes::Buf;
use hio::{Either, select, spawn_local, sync::AbortSource};
use mpath_core::wire::CloseReason;
use mpath_link::{AsyncLink, LinkAddr};

use super::{CLOSE_FLUSH_MAX, Core, DISCONNECT_DRAIN_MAX, InBuf, PUB_INTERVAL, SlabTxSink};
use crate::{
  pump::{TxProgress, flush_queue_async, flush_queue_sync, is_reliable_link},
  slab::SlabPage,
};

struct TxTaskGuard<L: AsyncLink<SlabPage>>(Rc<Core<L>>);

impl<L: AsyncLink<SlabPage>> Drop for TxTaskGuard<L> {
  fn drop(&mut self) {
    let left = self.0.tx_live.get().saturating_sub(1);
    self.0.tx_live.set(left);
    if left == 0 && self.0.rx_live.get() == 0 {
      self.0.task_done.notify_waiter_li();
    }
  }
}

impl<L: AsyncLink<SlabPage> + 'static> Core<L> {
  /// Feeds inbound datagrams (including kernel `UDP_GRO` coalesced batches)
  /// into the session and returns slab pages to the pool.
  fn drain_inbox(&self, now: Instant) {
    let mut inbox = mem::take(&mut *self.inbox.borrow_mut());
    for pkt in inbox.drain(..) {
      let live_gen = self
        .link_li
        .borrow()
        .get(pkt.link_idx)
        .and_then(Option::as_ref)
        .map_or(0, |s| s.epoch);
      if live_gen != pkt.link_gen {
        continue;
      }
      let head = usize::from(pkt.head);
      match pkt.buf {
        InBuf::Page(page) => {
          let slice = page.as_slice();
          let seg_len = usize::from(pkt.gso_seg);
          let chunk_len = if seg_len > 0 && slice.len() > seg_len {
            seg_len
          } else {
            slice.len()
          };
          if chunk_len > 0 {
            let mut cached_pid = self.find_path(pkt.link_idx, pkt.src);
            let mut arena = self.rx_arena.borrow_mut();
            let mut io = self.io.borrow_mut();
            for seg in slice.chunks(chunk_len) {
              let plain = &seg[head.min(seg.len())..];
              let path_id = match cached_pid {
                Some(pid) => pid,
                None => {
                  drop(io);
                  let pid = self.route(pkt.link_idx, pkt.src, plain, now);
                  io = self.io.borrow_mut();
                  cached_pid = pid;
                  let Some(pid) = pid else {
                    continue;
                  };
                  pid
                }
              };
              io.deliver_plain(path_id, plain, pkt.ecn, &mut arena, now);
            }
          }
        }
        InBuf::Bytes(mut bytes) => {
          let seg_len = usize::from(pkt.gso_seg);
          let mut cached_pid = self.find_path(pkt.link_idx, pkt.src);
          let mut io = self.io.borrow_mut();
          while !bytes.is_empty() {
            let take = if seg_len > 0 {
              seg_len.min(bytes.len())
            } else {
              bytes.len()
            };
            let mut seg = bytes.split_to(take);
            if head > 0 {
              seg.advance(head.min(seg.len()));
            }
            let path_id = match cached_pid {
              Some(pid) => pid,
              None => {
                drop(io);
                let pid = self.route(pkt.link_idx, pkt.src, &seg, now);
                io = self.io.borrow_mut();
                cached_pid = pid;
                let Some(pid) = pid else {
                  if seg_len == 0 {
                    break;
                  }
                  continue;
                };
                pid
              }
            };
            io.deliver_plain_bytes(path_id, seg, pkt.ecn, now);
            if seg_len == 0 {
              break;
            }
          }
        }
      }
    }
    let mut cur = self.inbox.borrow_mut();
    if cur.is_empty() {
      *cur = inbox;
    }
  }

  /// Starts one detached flush task per blocked path so a slow TCP stream or a
  /// full UDP queue never freezes the shared driver round.
  fn dispatch_tx(&self, core: &Rc<Self>) {
    let path_cnt = {
      let tx = self.tx.borrow();
      self.bind_li.borrow().len().min(tx.bucket_li.len())
    };
    self.tx.borrow_mut().ensure_path(path_cnt.saturating_sub(1));
    for want_reliable in [false, true] {
      for path_id in 0..path_cnt {
        {
          let tx = self.tx.borrow();
          if tx.bucket_li[path_id].is_empty() || tx.busy_li.get(path_id).copied().unwrap_or(false) {
            continue;
          }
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
              .and_then(Option::as_ref)
              .map(|slot| (Rc::clone(&slot.link), Rc::clone(&slot.stop), remote))
          });
        let Some((link, link_stop, remote)) = target else {
          self.tx.borrow_mut().drain_bucket(path_id);
          continue;
        };
        if is_reliable_link(link.meta().caps) != want_reliable {
          continue;
        }
        let progress = {
          let mut tx = self.tx.borrow_mut();
          flush_queue_sync(
            link.as_ref(),
            remote,
            &mut tx.bucket_li[path_id],
            |payload_len| {
              self
                .io
                .borrow_mut()
                .session
                .on_path_emsgsize(path_id, payload_len, Instant::now());
              self.local_notify.notify_one();
            },
          )
        };
        match progress {
          TxProgress::Drained => {}
          TxProgress::Fatal => {
            self.tx.borrow_mut().drain_bucket(path_id);
            self
              .io
              .borrow_mut()
              .session
              .on_path_lost(path_id, Instant::now());
            self.local_notify.notify_one();
          }
          TxProgress::Blocked => Self::spawn_tx_flush(core, path_id, link, link_stop, remote),
        }
      }
    }
  }

  /// Moves queued pages of `path_id` into a detached TX task; pages emitted
  /// while it runs are appended to the same bucket and picked up in order.
  fn spawn_tx_flush(
    core: &Rc<Self>,
    path_id: usize,
    link: Rc<L>,
    link_stop: Rc<AbortSource>,
    remote: LinkAddr,
  ) {
    let path_gen = {
      let mut tx = core.tx.borrow_mut();
      tx.ensure_path(path_id);
      if tx.busy_li[path_id] {
        return;
      }
      tx.busy_li[path_id] = true;
      tx.gen_li[path_id]
    };
    core.tx_live.set(core.tx_live.get() + 1);
    let core = Rc::clone(core);
    spawn_local(async move {
      let _guard = TxTaskGuard(Rc::clone(&core));
      let mut stop_fut = pin!(core.stop.aborted());
      let mut link_stop_fut = pin!(link_stop.aborted());
      loop {
        let mut queue = {
          let mut tx = core.tx.borrow_mut();
          if tx.gen_li.get(path_id).copied() != Some(path_gen) {
            break;
          }
          tx.bucket_li
            .get_mut(path_id)
            .map(mem::take)
            .unwrap_or_default()
        };
        if queue.is_empty() {
          break;
        }
        let flush_fut = flush_queue_async(link.as_ref(), remote, &mut queue, |payload_len| {
          if core.tx.borrow().gen_li.get(path_id).copied() == Some(path_gen) {
            core
              .io
              .borrow_mut()
              .session
              .on_path_emsgsize(path_id, payload_len, Instant::now());
            core.local_notify.notify_one();
          }
        });
        match select(stop_fut.as_mut(), select(link_stop_fut.as_mut(), flush_fut)).await {
          Either::Left(()) | Either::Right(Either::Left(())) => {
            break;
          }
          Either::Right(Either::Right(true)) => {
            drop(queue);
            let matched = {
              let mut tx = core.tx.borrow_mut();
              if tx.gen_li.get(path_id).copied() == Some(path_gen) {
                tx.retire_path(path_id);
                true
              } else {
                false
              }
            };
            if matched {
              core
                .io
                .borrow_mut()
                .session
                .on_path_lost(path_id, Instant::now());
              core.local_notify.notify_one();
            }
            break;
          }
          Either::Right(Either::Right(false)) => {}
        }
      }
      let mut tx = core.tx.borrow_mut();
      if tx.gen_li.get(path_id).copied() == Some(path_gen) {
        tx.busy_li[path_id] = false;
      }
      core.local_notify.notify_one();
    })
    .detach();
  }

  /// One driver round; returns `(alive, emitted_any)`.
  pub(super) fn drive(&self, core: &Rc<Self>, now: Instant) -> (bool, bool) {
    // Process incoming ACKs/window updates first to free send window before pumping commands.
    self.drain_inbox(now);
    {
      let mut io = self.io.borrow_mut();
      io.apply_cmd_li(now, DISCONNECT_DRAIN_MAX, CLOSE_FLUSH_MAX);
    }
    self.expand(now);
    let (did_tx, exhausted) = {
      let mut io = self.io.borrow_mut();
      io.deliver_dgram_li();
      io.deliver_chunk_li();
      io.maybe_close(now);
      let mut sink = SlabTxSink {
        pool: &self.pool,
        bucket_li: self.tx.borrow_mut(),
        link_li: self.link_li.borrow(),
        bind_li: self.bind_li.borrow(),
        staged: None,
        did_tx: false,
        exhausted: false,
      };
      io.session.poll_transmit_into(now, &mut sink);
      (sink.did_tx, sink.exhausted)
    };
    if exhausted {
      self
        .io
        .borrow_mut()
        .session
        .close(CloseReason::Shutdown, now);
    }
    if did_tx {
      self.dispatch_tx(core);
    }
    let tx_idle = self.tx.borrow().is_idle();
    let mut io = self.io.borrow_mut();
    io.publish_view(now, PUB_INTERVAL);
    let closed_ready = io.close_drain_done(now, tx_idle, DISCONNECT_DRAIN_MAX);
    (!closed_ready, did_tx)
  }
}
