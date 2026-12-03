use std::{mem, time::Instant};

use mpath_link::LinkAddr;

use super::{ACK_IMMEDIATE_PKT, ACK_WARMUP_EVERY, ACK_WARMUP_PKT, MpSession, Role, RtxJob};
use crate::{
  path::{INLINE_SKIP_LEN, LinkPath, PathState, UNSET_NS},
  wire::{CloseReason, DATA_HEAD_LEN, Frame, HEADER_LEN, PacketKind, PathProbe, SkipSeq},
};

impl MpSession {
  /// Marks expansion done, registers all peer-advertised ports on `base.ip`,
  /// and returns diagonal `(link_idx, remote)` pairs not already registered.
  #[must_use]
  pub fn plan_peer_port_expansion(
    &mut self,
    base: LinkAddr,
    link_cnt: usize,
  ) -> Vec<(usize, LinkAddr)> {
    if !self.is_active() || self.expanded || self.path_li.is_empty() || link_cnt == 0 {
      return Vec::new();
    }
    self.expanded = true;
    let port_li = mem::take(&mut self.peer_port_li);
    if port_li.is_empty() {
      return Vec::new();
    }
    for &port in &port_li {
      let mut remote = base;
      remote.port_hint = port;
      self.register_peer_addr(remote);
    }
    let avail = self.cfg.path_max.saturating_sub(self.path_li.len());
    if avail == 0 {
      return Vec::new();
    }
    let candidate_cnt = link_cnt.max(port_li.len());
    let mut out = Vec::with_capacity(avail.min(candidate_cnt));
    for (link_idx, &port) in (0..link_cnt)
      .cycle()
      .zip(port_li.iter().cycle())
      .take(candidate_cnt)
    {
      if out.len() >= avail {
        break;
      }
      let mut remote = base;
      remote.port_hint = port;
      let link_u16 = u16::try_from(link_idx).unwrap_or(u16::MAX);
      let exists = self
        .path_li
        .iter()
        .any(|p| p.link_idx == link_u16 && p.remote == remote);
      if !exists {
        out.push((link_idx, remote));
      }
    }
    out
  }

  /// Per-path payload budget: `min(path.mtu, peer_mtu)` minus frame, SkipSeq, and optional FEC slack.
  #[must_use]
  pub(crate) fn path_payload_budget(&self, path_id: usize) -> usize {
    let fec_reserve = if self.cfg.fec_parity_cnt > 0 { 28 } else { 0 };
    self.path_li.get(path_id).map_or(0, |p| {
      usize::from(p.mtu)
        .min(usize::from(self.peer_mtu()))
        .saturating_sub(HEADER_LEN + DATA_HEAD_LEN + 1 + INLINE_SKIP_LEN + fec_reserve)
    })
  }

  /// Refills every path's control token bucket.
  pub(crate) fn refill_ctl_all(&mut self, now_ns: u64) {
    for path in &mut self.path_li {
      path.refill_ctl(&self.cfg, now_ns);
    }
  }

  #[must_use]
  pub(crate) fn close_reason(&self) -> CloseReason {
    match self.state {
      super::SessionState::Closed(reason) => reason,
      _ => CloseReason::Normal,
    }
  }

  pub(crate) fn finish_close_flush(&mut self) {
    self.close_flush = false;
  }

  #[must_use]
  pub(crate) fn ack_every_thresh(&self, path: &LinkPath) -> u16 {
    let base = self.cfg.ack_every_pkt.max(1);
    if path.rcv.recv_pkt <= ACK_IMMEDIATE_PKT {
      1
    } else if path.rcv.recv_pkt < ACK_WARMUP_PKT {
      ACK_WARMUP_EVERY.min(base)
    } else if path.flight.len() > 64 || self.rate_bps >= 50_000_000 {
      base.saturating_mul(2).min(16)
    } else {
      base
    }
  }

  #[must_use]
  pub(crate) fn active_path_cnt(&self) -> usize {
    self.path_li.iter().filter(|p| p.state.is_live()).count()
  }

  #[must_use]
  pub(crate) fn has_other_live_path(&self, exclude: usize) -> bool {
    self
      .path_li
      .iter()
      .enumerate()
      .any(|(i, p)| i != exclude && p.state.is_live())
  }

  pub fn drain_path(&mut self, path_id: usize) {
    let Some(path) = self.path_li.get_mut(path_id) else {
      return;
    };
    if !path.state.is_live() {
      return;
    }
    path.state = if path.flight.is_empty() {
      PathState::Closed
    } else {
      PathState::Draining
    };
  }

  pub(super) fn drain_flight_to_rtx(&mut self, path_id: usize, now_ns: u64) {
    let Some(path) = self.path_li.get_mut(path_id) else {
      return;
    };
    let slot = path.slot;
    let mut flight = mem::take(&mut path.flight);
    flight.drain_non_handshake(|seq, sent| {
      if sent.is_unreliable() {
        self.queue_skip(SkipSeq { slot, seq }, now_ns);
        return;
      }
      if sent.kind == PacketKind::Data {
        self.credit_wnd(u64::from(sent.size));
      }
      // A lost carrier must never drop reliable data. The queue is bounded by
      // the flight table that already held these packets; ACK-driven repair
      // paths still respect RTX_CAP to avoid duplicating work.
      self.rtx_li.push_back(RtxJob {
        kind: sent.kind,
        class: sent.class,
        body: sent.body,
        try_cnt: sent.reinject.saturating_add(1),
        home: path_id,
        home_slot: slot,
        orig_seq: seq,
        fresh_seq: false,
        retire_orig: true,
      });
    });
    if let Some(path) = self.path_li.get_mut(path_id) {
      path.flight = flight;
    }
  }

  pub(crate) fn demote_path_to_probe(&mut self, path_id: usize, now_ns: u64) {
    let Some(path) = self.path_li.get_mut(path_id) else {
      return;
    };
    if !path.state.is_live() {
      return;
    }
    path.state = PathState::Probe;
    path.activate_try_cnt = 0;
    path.activate_at_ns = now_ns.min(UNSET_NS - 1);
    path.pto_backoff = 0;
    self.drain_flight_to_rtx(path_id, now_ns);
  }

  pub fn on_path_lost(&mut self, path_id: usize, now: Instant) {
    let now_ns = self.rel_ns(now);
    let Some(path) = self.path_li.get_mut(path_id) else {
      return;
    };
    if path.state == PathState::Closed {
      return;
    }
    path.state = PathState::Closed;
    path.activate_at_ns = UNSET_NS;
    path.probe_token = 0;
    path.lane[0].on_timeout(now);
    path.lane[1].on_timeout(now);
    path.rate_est.on_timeout(now_ns);
    self.drain_flight_to_rtx(path_id, now_ns);
  }

  #[must_use]
  pub fn find_rebind_path(
    &self,
    link_idx: usize,
    src: LinkAddr,
    peer_slot: u8,
  ) -> Option<(usize, LinkAddr)> {
    let same_peer = |path: &LinkPath| {
      usize::from(path.link_idx) == link_idx
        && path.remote.kind == src.kind
        && path.remote.ip == src.ip
        && path.remote.scope_id == src.scope_id
        && path.remote.port_hint != src.port_hint
    };
    for (path_id, path) in self.path_li.iter().enumerate() {
      if path.retired {
        continue;
      }
      if same_peer(path)
        && (path.rcv.peer_slot == Some(peer_slot)
          || (self.role != Role::Server && path.rcv.peer_slot.is_none() && path.slot == peer_slot))
      {
        return Some((path_id, path.remote));
      }
    }
    if self.role != Role::Server && self.path_li.len() == 1 {
      let path = &self.path_li[0];
      if !path.retired && path.rcv.peer_slot.is_none() && same_peer(path) {
        return Some((0, path.remote));
      }
    }
    None
  }

  pub fn rebind_path(&mut self, path_id: usize, new_remote: LinkAddr, now: Instant) {
    let role = self.role;
    let token = getrandom::u64().unwrap_or(1) | 1;
    let Some(path) = self.path_li.get_mut(path_id) else {
      return;
    };
    if path.state == PathState::Closed {
      return;
    }
    path.remote = new_remote;
    path.rx_unverified = 0;
    path.tx_unverified = 0;
    path.validated = role == Role::Client;
    path.probe_token = token;
    if !path.reliable {
      path.state = PathState::Active;
      path.pto_backoff = 0;
    }
    let _ = now;
    self.register_peer_addr(new_remote);
    self.queue_ctl(
      path_id,
      PacketKind::PathProbe,
      Frame::PathProbe(PathProbe { token, pad_len: 0 }),
    );
    if new_remote.port_hint != 0 {
      self.announce_observed_addr(path_id, new_remote);
    }
  }

  #[must_use]
  pub(crate) fn path_mtu_ceiling(&self, path: &LinkPath) -> u16 {
    self.cfg.mtu_ceiling(path.ipv6).min(self.peer_mtu())
  }

  pub fn on_path_emsgsize(&mut self, path_id: usize, pkt_len: usize, now: Instant) {
    let now_ns = self.rel_ns(now);
    let Some(path) = self.path_li.get_mut(path_id) else {
      return;
    };
    if path.reliable || !path.state.is_live() {
      return;
    }
    let failed = u16::try_from(pkt_len).unwrap_or(u16::MAX);
    path.note_emsgsize(failed, now_ns);
  }
}
