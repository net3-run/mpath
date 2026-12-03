use std::time::Instant;

use mpath_cc::CongestionMode;
use mpath_link::LinkAddr;

use super::MpSession;
use crate::{
  class::StreamClass,
  session::SessionState,
  wire::{CloseReason, Frame, PacketKind},
};

impl MpSession {
  #[must_use]
  pub const fn observed_addr(&self) -> Option<LinkAddr> {
    self.observed_addr
  }

  pub(crate) const fn set_observed_addr(&mut self, addr: LinkAddr) {
    self.observed_addr = Some(addr);
  }

  /// Queues a peer-observed address notification on `path_id`.
  pub fn announce_observed_addr(&mut self, path_id: usize, addr: LinkAddr) {
    self.queue_ctl(path_id, PacketKind::ObservedAddr, Frame::ObservedAddr(addr));
  }

  #[must_use]
  pub(crate) fn stream_queue_empty(&self, stream_id: u32) -> bool {
    self
      .stream_of
      .get(&stream_id)
      .is_some_and(|s| s.tx.is_empty() && s.frag.is_none())
  }

  pub(crate) fn note_ping(&mut self, now: Instant) {
    self.last_ping = now;
  }

  pub(crate) fn credit_wnd(&mut self, byte: u64) {
    self.peer_wnd_used = self.peer_wnd_used.saturating_sub(byte);
  }

  pub(crate) fn charge_wnd(&mut self, byte: u64) {
    self.peer_wnd_used = self.peer_wnd_used.saturating_add(byte);
  }

  pub(crate) fn smooth_starved(&self, now: Instant) -> bool {
    self.has_pending(StreamClass::Smooth)
      && now.saturating_duration_since(self.last_smooth_tx) >= self.cfg.smooth_floor
  }

  pub(crate) fn note_smooth_tx(&mut self, now: Instant) {
    self.last_smooth_tx = now;
  }

  #[must_use]
  pub fn delivery_rate_bps(&self) -> u64 {
    self.path_li.iter().map(|p| p.sensor.bw_bps()).sum()
  }

  #[must_use]
  #[inline]
  pub const fn last_recv_at(&self) -> Instant {
    self.last_recv
  }

  pub fn set_congestion_mode(&mut self, mode: CongestionMode, now: Instant) {
    self.cc_mode = Some(mode);
    for path in &mut self.path_li {
      if path.reliable {
        continue;
      }
      path.lane[0].switch_mode(mode, now);
      path.lane[1].switch_mode(mode, now);
    }
  }

  pub fn close(&mut self, reason: CloseReason, now: Instant) {
    if self.is_closed() {
      return;
    }
    self.state = SessionState::Closed(reason);
    self.close_flush = true;
    let _ = now;
  }

  #[must_use]
  pub const fn close_pending(&self) -> bool {
    self.close_flush
  }

  #[must_use]
  pub fn has_tx_backlog(&self) -> bool {
    !self.rtx_li.is_empty()
      || !self.pending_skip.is_empty()
      || self.ready_tx_ordered.iter().any(|q| !q.is_empty())
      || self.ready_tx_unordered.iter().any(|q| !q.is_empty())
      || self.path_li.iter().any(|p| p.flight.has_data())
  }

  pub(crate) fn ts_us(&self, now: Instant) -> u32 {
    let us = now.saturating_duration_since(self.base).as_micros() as u64;
    (us & 0xFFFF_FFFF) as u32
  }
}
