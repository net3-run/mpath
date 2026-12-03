use std::time::Instant;

use mpath_cc::MSS_BYTE;

use super::path::{anti_amp_ok, path_fits};
use crate::{
  class::StreamClass,
  path::PathState,
  session::{
    MpSession,
    tx::LaneBudget,
    tx_data::{RTX_CTL_ESCAPE_MAX, RTX_DATA_ESCAPE_MAX},
  },
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RtxTier {
  Blocked,
  Escape,
  InWindow,
}

#[expect(
  clippy::too_many_arguments,
  reason = "flat retransmit hot path keeps per-packet state explicit"
)]
pub(crate) fn rtx_tier(
  session: &MpSession,
  path_id: usize,
  class: StreamClass,
  need_u64: u64,
  escape: usize,
  now: Instant,
  budget: &mut LaneBudget,
) -> RtxTier {
  let path = &session.path_li[path_id];
  if !anti_amp_ok(session, path, need_u64) {
    return RtxTier::Blocked;
  }
  if path.reliable {
    return RtxTier::InWindow;
  }
  let lane = path.lane_of(class);
  let d = lane.decision(now);
  let headroom = d.cwnd.saturating_sub(d.inflight);
  if class == StreamClass::Control {
    return if headroom >= need_u64 {
      RtxTier::InWindow
    } else if escape < RTX_CTL_ESCAPE_MAX {
      RtxTier::Escape
    } else {
      RtxTier::Blocked
    };
  }
  // Pacing is accounted by `on_sent_at` when the packet is emitted, exactly
  // like fresh data. A strict `pacing_wait_for` gate here made retransmissions
  // need a few more bytes of EDT credit than the data path, so fresh data
  // always won the release instant and a queued retransmission starved forever.
  if headroom >= need_u64 {
    // Fresh data gates on its payload budget, not the full wire size; use the
    // same credit floor so a retransmission is not a few bytes stricter and
    // loses the release instant to a new-data packet forever.
    let floor = u64::try_from(session.path_payload_budget(path_id))
      .unwrap_or(0)
      .max(1);
    if budget.avail(session, path_id, class, now) >= need_u64.min(floor) {
      RtxTier::InWindow
    } else {
      RtxTier::Blocked
    }
  } else if escape < RTX_DATA_ESCAPE_MAX
    && (d.inflight < d.cwnd.saturating_add(MSS_BYTE) || d.inflight == 0)
  {
    RtxTier::Escape
  } else {
    RtxTier::Blocked
  }
}

#[derive(Clone, Copy)]
pub(crate) struct ReinjectReq {
  pub class: StreamClass,
  pub need: usize,
  pub home: usize,
  pub try_cnt: u8,
  pub escape: usize,
}

type ReinjectPick = (usize, RtxTier, u64);

pub(crate) fn reinject_path(
  session: &MpSession,
  req: ReinjectReq,
  now: Instant,
  _now_ns: u64,
  budget: &mut LaneBudget,
) -> Option<(usize, RtxTier)> {
  let ReinjectReq {
    class,
    need,
    home,
    try_cnt,
    escape,
  } = req;
  let path_cnt = session.path_li.len();
  if path_cnt == 0 {
    return None;
  }
  let peer_mtu = usize::from(session.peer_mtu());
  let need_u64 = u64::try_from(need).unwrap_or(u64::MAX);
  let fits = |i: usize| path_fits(&session.path_li[i], peer_mtu, need);
  let start = (home + usize::from(try_cnt)) % path_cnt;
  let mut best: [Option<ReinjectPick>; 4] = [None; 4];
  for off in 0..path_cnt {
    let i = (start + off) % path_cnt;
    if i == home || !fits(i) {
      continue;
    }
    let tier = rtx_tier(session, i, class, need_u64, escape, now, budget);
    let slot_idx = match (session.path_li[i].state, tier) {
      (PathState::Active, RtxTier::InWindow) => 0,
      (PathState::Active, RtxTier::Escape) => 1,
      (PathState::Standby, RtxTier::InWindow) => 2,
      (PathState::Standby, RtxTier::Escape) => 3,
      _ => continue,
    };
    let eta = session.path_li[i].eta_us(class, need, now);
    if best[slot_idx].is_none_or(|(_, _, b)| eta < b) {
      best[slot_idx] = Some((i, tier, eta));
    }
  }
  if let Some((i, tier, _)) = best.into_iter().flatten().next() {
    return Some((i, tier));
  }
  if home < path_cnt && fits(home) {
    let tier = rtx_tier(session, home, class, need_u64, escape, now, budget);
    if tier != RtxTier::Blocked {
      return Some((home, tier));
    }
  }
  None
}
