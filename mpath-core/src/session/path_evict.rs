use std::{cmp::Reverse, time::Instant};

use mpath_link::LinkAddr;

use super::{MpSession, PATH_IDLE_EVICT_NS};
use crate::path::{FlightRing, LinkPath, PathRecv, PathState, UNSET_NS};

/// Eviction rank: `(tier, Reverse(idle_ns), path_id)`; lower is evicted first.
type EvictRank = (u8, Reverse<u64>, usize);

/// One path slot retired so a replacement can take it over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetiredPath {
  /// Slot index whose path is now inert; the next add reuses this index.
  pub path_id: usize,
  /// Link the driver must detach (close its socket and stop its RX task).
  pub link_idx: u16,
  /// Remote address of the retired path, for route-map cleanup.
  pub remote: LinkAddr,
  /// Wire slot id of the retired path; the replacement keeps it.
  pub slot: u8,
}

impl MpSession {
  /// Retires the least recently used path that is not the primary data path
  /// and holds no unacked reliable bytes.
  ///
  /// Dead paths (`Closed`/`Draining`/`Probe`) are preferred, then live paths
  /// that have been idle far longer than any RTT. The primary path (the live
  /// path with the most delivered bytes) and reliable fallback links are never
  /// candidates, and at least one path always survives. The caller takes the
  /// freed slot over with [`MpSession::add_path_at`].
  pub fn retire_stale_path(&mut self, now: Instant) -> Option<RetiredPath> {
    let now_ns = self.rel_ns(now);
    let path_id = self.evict_candidate(now_ns)?;
    self.retire_path(path_id, now)
  }

  /// Retires one specific path and leaves an inert slot the next
  /// [`MpSession::add_path_with_meta`] takes over, continuing that slot's wire
  /// identity.
  ///
  /// A path whose flight still holds reliable data is refused: dropping it
  /// would strand payload the peer could still `una` past. Callers stop the
  /// path first with [`MpSession::drain_path`] or [`MpSession::on_path_lost`],
  /// which reinject exactly those bytes onto the sibling paths. Unreliable and
  /// control leftovers are retired with `SkipSeq`s here so the peer's `una`
  /// closes over them instead of stalling on a hole that never fills.
  ///
  /// Refuses to retire the last path, the last live path, or a path with
  /// unacked data. Returns `None` for an unknown or already retired id.
  pub fn retire_path(&mut self, path_id: usize, now: Instant) -> Option<RetiredPath> {
    let now_ns = self.rel_ns(now);
    let retired = {
      let path = self.path_li.get(path_id)?;
      let remaining = self.path_li.iter().filter(|p| !p.retired).count();
      if path.retired
        || remaining <= 1
        || path.flight.has_data()
        || (path.state.is_live() && self.active_path_cnt() <= 1)
      {
        return None;
      }
      RetiredPath {
        path_id,
        link_idx: path.link_idx,
        remote: path.remote,
        slot: path.slot,
      }
    };
    // Only non-data carriers (datagrams and control frames) remain: reliable
    // data is refused above. Retire their wire seqs so the peer's `una` closes
    // over them instead of stalling on a hole that will never be filled.
    self.drain_flight_to_rtx(path_id, now_ns);
    // Control packets queued for this slot would be retried forever once its
    // link leaves the driver, so drop them; the handshake flag follows the
    // paths that remain.
    self.pending_ctl.retain(|(p, ..)| *p != path_id);
    let path = &mut self.path_li[path_id];
    path.retired = true;
    path.state = PathState::Closed;
    path.flight = FlightRing::new();
    path.activate_at_ns = UNSET_NS;
    path.probe_token = 0;
    path.pto_backoff = 0;
    path.validated = false;
    path.rx_unverified = 0;
    path.tx_unverified = 0;
    path.lane[0].on_timeout(now);
    path.lane[1].on_timeout(now);
    path.rate_est.on_timeout(now_ns);
    path.rcv = PathRecv::default();
    path.fec_enc = None;
    path.fec_dec = None;
    path.lost_ring = None;
    path.lost_active = 0;
    path.lost_head = 0;
    path.reordered_cnt = 0;
    path.reorder_at_ns = UNSET_NS;
    path.highest_acked_seq = 0;
    path.has_highest_acked = false;
    path.latest_acked_at_ns = UNSET_NS;
    path.peer_ce_cnt = 0;
    self.handshake_flight_live = self.path_li.iter().any(|p| p.flight.has_handshake());
    Some(retired)
  }

  /// Index of the live path that currently carries the most data, if any.
  #[must_use]
  fn primary_path(&self) -> Option<usize> {
    self
      .path_li
      .iter()
      .enumerate()
      .filter(|(_, p)| p.state.is_live() && !p.retired)
      .min_by_key(|(id, p)| (Reverse(p.delivered), *id))
      .map(|(id, _)| id)
  }

  /// Picks the cheapest slot to recycle: dead paths first, then live paths
  /// that have been idle far longer than any RTT. Ties break on the longest
  /// idle time.
  fn evict_candidate(&self, now_ns: u64) -> Option<usize> {
    let primary = self.primary_path();
    let live_cnt = self.active_path_cnt();
    let remaining = self.path_li.iter().filter(|p| !p.retired).count();
    if remaining <= 1 {
      return None;
    }
    let mut best: Option<EvictRank> = None;
    for (id, path) in self.path_li.iter().enumerate() {
      if path.retired || path.reliable || Some(id) == primary {
        continue;
      }
      let live = path.state.is_live();
      if live && live_cnt <= 1 {
        continue;
      }
      let idle_ns = now_ns.saturating_sub(last_activity(path));
      if path.flight.has_data() {
        continue;
      }
      let tier = if !live {
        0
      } else if path.flight.is_empty() && idle_ns >= PATH_IDLE_EVICT_NS {
        1
      } else {
        continue;
      };
      let rank = (tier, Reverse(idle_ns), id);
      if best.is_none_or(|b| rank < b) {
        best = Some(rank);
      }
    }
    best.map(|(_, _, id)| id)
  }
}

/// Newest timestamp of inbound traffic, ACK progress or activation attempt.
#[must_use]
fn last_activity(path: &LinkPath) -> u64 {
  let stamp = |ns: u64| if ns == UNSET_NS { 0 } else { ns };
  stamp(path.rcv.last_recv_ns).max(stamp(path.latest_acked_at_ns))
}
