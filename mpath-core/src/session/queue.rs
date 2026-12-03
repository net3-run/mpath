use std::time::Instant;

use super::{
  MpSession, PENDING_CTL_CAP, PENDING_SKIP_CAP, SKIP_RETRY_CEIL_NS, SKIP_RETRY_FLOOR_NS,
  SKIP_RETRY_MAX, SkipPending, WND_ANNOUNCE_STEP, seq_ahead, skip_key,
};
use crate::{
  path::UNSET_NS,
  wire::{CloseReason, Frame, PacketKind, SkipSeq},
};

impl MpSession {
  pub(crate) fn note_recv(&mut self, now: Instant) {
    self.last_recv = now;
  }

  pub(crate) fn set_peer_wnd(&mut self, wnd: u64) {
    self.peer_wnd = wnd;
  }

  pub(crate) fn set_closed(&mut self, reason: CloseReason) {
    if !self.is_closed() {
      self.state = super::SessionState::Closed(reason);
    }
    self.close_flush = false;
    self.pending_ctl.clear();
    for path in &mut self.path_li {
      path.rcv.ack_due = false;
      path.rcv.ack_immediate = false;
    }
  }

  /// Queues a control packet built in receive context.
  pub(crate) fn queue_ctl(&mut self, path_id: usize, kind: PacketKind, frame: Frame) {
    if self.path_li.get(path_id).is_none_or(|p| p.retired) {
      return;
    }
    if self.pending_ctl.len() < PENDING_CTL_CAP {
      self.pending_ctl.push_back((path_id, kind, frame));
    }
  }

  /// Queues a wire-seq retirement for reliable batched transmission.
  pub(crate) fn queue_skip(&mut self, skip: SkipSeq, now_ns: u64) {
    for path in &mut self.path_li {
      if path.slot == skip.slot {
        path.mark_lost_retired(skip.seq, now_ns);
      }
    }
    if self.pending_skip.len() < PENDING_SKIP_CAP {
      self.pending_skip.push_back(skip);
    }
  }

  /// Records a retirement that was actually emitted so it can be retried until
  /// the peer confirms it. Duplicate notes for one `(slot, seq)` collapse.
  pub(crate) fn note_skip_sent(&mut self, skip: SkipSeq) {
    let key = skip_key(skip);
    if !self.skip_seen.insert(key) {
      return;
    }
    if self.skip_pending.len() < PENDING_SKIP_CAP {
      self.skip_pending.push(SkipPending { skip, tries: 0 });
    } else {
      // Capacity refusal must not leave an untracked key behind.
      self.skip_seen.remove(&key);
    }
  }

  /// Drops retirements the peer's cumulative `una` on `slot` has now covered.
  pub(crate) fn confirm_skip(&mut self, slot: u8, una: u32) {
    if self.skip_pending.is_empty() {
      return;
    }
    let seen = &mut self.skip_seen;
    self.skip_pending.retain(|p| {
      let keep = p.skip.slot != slot || !seq_ahead(una, p.skip.seq);
      if !keep {
        seen.remove(&skip_key(p.skip));
      }
      keep
    });
  }

  /// Re-queues unconfirmed retirements once per RTT. A lost `Ack+SkipSeq`
  /// packet must never leave a permanent hole, so retries are bounded only by
  /// the per-entry try cap and the queue capacity.
  pub(crate) fn retry_skip(&mut self, now_ns: u64) {
    if self.skip_pending.is_empty() || now_ns < self.skip_retry_ns {
      return;
    }
    let srtt_ns = self
      .path_li
      .iter()
      .map(|p| u64::try_from(p.sensor.srtt().as_nanos()).unwrap_or(u64::MAX))
      .filter(|&ns| ns > 0)
      .min()
      .unwrap_or(SKIP_RETRY_FLOOR_NS);
    self.skip_retry_ns =
      now_ns.saturating_add(srtt_ns.clamp(SKIP_RETRY_FLOOR_NS, SKIP_RETRY_CEIL_NS));
    for i in 0..self.skip_pending.len() {
      if self.pending_skip.len() >= PENDING_SKIP_CAP {
        break;
      }
      let Some(p) = self.skip_pending.get_mut(i) else {
        break;
      };
      if p.tries >= SKIP_RETRY_MAX {
        continue;
      }
      p.tries += 1;
      let skip = p.skip;
      self.pending_skip.push_back(skip);
    }
    let seen = &mut self.skip_seen;
    self.skip_pending.retain(|p| {
      let keep = p.tries < SKIP_RETRY_MAX;
      if !keep {
        seen.remove(&skip_key(p.skip));
      }
      keep
    });
  }

  /// Announces receive-window growth via a `WindowUpdate` on the first live path.
  pub(crate) fn maybe_announce_wnd(&mut self) {
    let wnd = self.advertised_wnd();
    if wnd > self.wnd_announced + WND_ANNOUNCE_STEP
      && let Some(path_id) = self.path_li.iter().position(|p| p.state.is_live())
    {
      self.wnd_announced = wnd;
      self.queue_ctl(path_id, PacketKind::WindowUpdate, Frame::WindowUpdate(wnd));
    }
  }

  pub(crate) fn clear_ack_due(&mut self, path_id: usize, now_ns: u64) {
    if let Some(path) = self.path_li.get_mut(path_id) {
      path.rcv.ack_due = false;
      path.rcv.ack_from_ns = UNSET_NS;
      path.rcv.ack_eliciting_cnt = 0;
      path.rcv.ack_immediate = false;
      path.rcv.ooo_run = 0;
      path.rcv.last_ack_at_ns = now_ns.min(UNSET_NS - 1);
    }
  }

  pub(crate) fn note_ack_sent(&mut self, path_id: usize, has_holes: bool, now_ns: u64) {
    self.clear_ack_due(path_id, now_ns);
    if let Some(path) = self.path_li.get_mut(path_id) {
      if has_holes {
        path.rcv.snack_una = Some(path.rcv.bm.una());
        path.rcv.snack_hole_epoch = path.rcv.bm.hole_epoch();
      } else {
        path.rcv.snack_una = None;
        path.rcv.snack_hole_epoch = 0;
      }
    }
  }
}
