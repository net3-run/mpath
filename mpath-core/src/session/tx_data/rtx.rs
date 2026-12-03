use std::time::{Duration, Instant};

use mpath_cc::MSS_BYTE;

use super::data::emit_tail_clone;
use crate::{
  class::StreamClass,
  config::MTU_MIN,
  path::{INLINE_SKIP_LEN, PathState, SentBody, SentPacket},
  session::{
    MpSession, RtxJob,
    rx_seq::RTX_CAP,
    tx::{LaneBudget, TxOut, TxSink},
    tx_sched::{ReinjectReq, RtxTier, reinject_path, rtx_tier},
  },
  wire::{DATA_HEAD_LEN, FLAG_FIN, HEADER_LEN, Header, PacketKind, SkipSeq},
};

const PTO_COLLECT_PER_PATH: usize = 32;
const DEADLINE_CLONE_MAX: usize = 2;
const RTX_PEEK_MAX: usize = 8;

pub(crate) fn collect_pto(session: &mut MpSession, now: Instant, now_ns: u64) {
  for path_id in 0..session.path_li.len() {
    if session.rtx_li.len() >= RTX_CAP {
      return;
    }
    let (pto_high_ns, pto_smooth_ns) = {
      let Some(path) = session.path_li.get(path_id) else {
        continue;
      };
      if path.reliable || path.flight.is_empty() {
        continue;
      }
      (
        u64::try_from(path.effective_pto(StreamClass::Highspeed).as_nanos()).unwrap_or(u64::MAX),
        u64::try_from(path.effective_pto(StreamClass::Smooth).as_nanos()).unwrap_or(u64::MAX),
      )
    };
    let mut victim_li = [0u32; PTO_COLLECT_PER_PATH];
    let (cnt, persistent) = session.path_li[path_id].flight.collect_pto_victims(
      now_ns,
      pto_high_ns,
      pto_smooth_ns,
      &mut victim_li,
    );
    let mut data_lost = false;
    for &victim in &victim_li[..cnt] {
      if session.rtx_li.len() >= RTX_CAP {
        break;
      }
      let Some(sent) = session
        .path_li
        .get_mut(path_id)
        .and_then(|p| p.loss_take(victim, persistent, now, now_ns))
      else {
        continue;
      };
      let home_slot = session.path_li.get(path_id).map_or(0, |p| p.slot);
      if session.handle_lost_packet((path_id, home_slot), victim, sent, true, now_ns) {
        data_lost = true;
      }
    }
    if data_lost && let Some(path) = session.path_li.get_mut(path_id) {
      path.poll_blackhole(now_ns);
    }
    if let Some(path) = session.path_li.get_mut(path_id)
      && path.state == PathState::Draining
      && path.flight.is_empty()
    {
      path.state = PathState::Closed;
    }
    if cnt > 0 {
      let other_live = session.has_other_live_path(path_id);
      let (backoff_timeout, demote_probe) = if let Some(path) = session.path_li.get_mut(path_id) {
        path.pto_backoff = path.pto_backoff.saturating_add(1);
        (
          path.pto_backoff >= 4,
          path.pto_backoff >= 6 && path.mtu <= MTU_MIN && other_live,
        )
      } else {
        (false, false)
      };
      if demote_probe {
        session.demote_path_to_probe(path_id, now_ns);
      } else if backoff_timeout && let Some(path) = session.path_li.get_mut(path_id) {
        path.lane[0].on_timeout(now);
        path.lane[1].on_timeout(now);
        path.rate_est.on_timeout(now_ns);
      }
    }
  }
}

pub(crate) fn collect_deadline_reinject(session: &mut MpSession, now: Instant, now_ns: u64) {
  if session.active_path_cnt() < 2 || session.rtx_li.len() >= RTX_CAP {
    return;
  }
  let fast_srtt = session
    .path_li
    .iter()
    .filter(|p| {
      if p.state != PathState::Active || p.reliable || p.sensor.srtt().is_zero() {
        return false;
      }
      let lane = &p.lane[0];
      let d = lane.decision(now);
      lane.loss_ppm() < 50_000 && d.cwnd > d.inflight.saturating_add(2 * MSS_BYTE)
    })
    .map(|p| p.sensor.srtt())
    .min()
    .unwrap_or(Duration::ZERO);
  if fast_srtt.is_zero() {
    return;
  }
  let mut pushed = 0usize;
  for path_id in 0..session.path_li.len() {
    if pushed >= DEADLINE_CLONE_MAX || session.rtx_li.len() >= RTX_CAP {
      return;
    }
    let Some(path) = session.path_li.get_mut(path_id) else {
      continue;
    };
    if path.state != PathState::Active || path.reliable || path.flight.is_empty() {
      continue;
    }
    let path_srtt = path.sensor.srtt();
    if path_srtt.is_zero() || path_srtt <= fast_srtt.saturating_mul(2) {
      continue;
    }
    let threshold_ns = u64::try_from(
      fast_srtt
        .saturating_mul(3)
        .max(path_srtt.saturating_mul(3) / 2)
        .clamp(Duration::from_millis(40), Duration::from_millis(500))
        .as_nanos(),
    )
    .unwrap_or(500_000_000);
    let home_slot = path.slot;
    if let Some((orig_seq, kind, class, body, _size)) =
      path.flight.take_deadline_victim(now_ns, threshold_ns)
    {
      session.rtx_li.push_back(RtxJob {
        kind,
        class,
        body,
        try_cnt: 1,
        home: path_id,
        home_slot,
        orig_seq,
        fresh_seq: true,
        retire_orig: true,
      });
      pushed += 1;
    }
  }
}

fn split_job(job: &RtxJob, max_wire: usize) -> Option<(RtxJob, RtxJob)> {
  let SentBody::Data {
    stream_id,
    msg_seq,
    frag_offset,
    msg_len,
    flags,
    skip_slot,
    skip_seq,
    has_skip,
    payload,
  } = &job.body
  else {
    return None;
  };
  let overhead = HEADER_LEN + 1 + DATA_HEAD_LEN + if *has_skip { INLINE_SKIP_LEN } else { 0 };
  let max_payload = max_wire.checked_sub(overhead)?;
  if max_payload == 0 || payload.len() <= max_payload {
    return None;
  }
  let take = max_payload.min(payload.len() - 1);
  let head_payload = payload.slice(..take);
  let tail_payload = payload.slice(take..);
  let head = RtxJob {
    kind: job.kind,
    class: job.class,
    body: SentBody::Data {
      stream_id: *stream_id,
      msg_seq: *msg_seq,
      frag_offset: *frag_offset,
      msg_len: *msg_len,
      flags: *flags & !FLAG_FIN,
      skip_slot: *skip_slot,
      skip_seq: *skip_seq,
      has_skip: *has_skip,
      payload: head_payload,
    },
    try_cnt: job.try_cnt,
    home: job.home,
    home_slot: job.home_slot,
    orig_seq: job.orig_seq,
    fresh_seq: true,
    retire_orig: job.retire_orig,
  };
  let tail = RtxJob {
    kind: job.kind,
    class: job.class,
    body: SentBody::Data {
      stream_id: *stream_id,
      msg_seq: *msg_seq,
      frag_offset: frag_offset.saturating_add(take as u32),
      msg_len: *msg_len,
      flags: *flags,
      skip_slot: *skip_slot,
      skip_seq: *skip_seq,
      has_skip: false,
      payload: tail_payload,
    },
    try_cnt: job.try_cnt,
    home: job.home,
    home_slot: job.home_slot,
    orig_seq: job.orig_seq,
    fresh_seq: true,
    retire_orig: false,
  };
  Some((head, tail))
}

pub(crate) fn flush_rtx<S: TxSink>(
  session: &mut MpSession,
  txo: &mut TxOut<S>,
  now: Instant,
  now_ns: u64,
  budget: &mut LaneBudget,
) {
  let mut ctl_escape = 0usize;
  let mut data_escape = 0usize;
  while !txo.blocked() && !session.rtx_li.is_empty() {
    let scan = session.rtx_li.len().min(RTX_PEEK_MAX);
    let mut found: Option<(usize, usize, RtxTier)> = None;
    let mut split_target: Option<(usize, usize)> = None;
    for pos in 0..scan {
      let Some(job) = session.rtx_li.get(pos) else {
        break;
      };
      let esc = if job.class == StreamClass::Control {
        ctl_escape
      } else {
        data_escape
      };
      let need = HEADER_LEN + job.body.wire_len();
      if let Some((path_id, tier)) = reinject_path(
        session,
        ReinjectReq {
          class: job.class,
          need,
          home: job.home,
          try_cnt: job.try_cnt,
          escape: esc,
        },
        now,
        now_ns,
        budget,
      ) {
        found = Some((pos, path_id, tier));
        break;
      }
      if split_target.is_none() {
        let peer_mtu = usize::from(session.peer_mtu());
        let need_u64 = u64::try_from(need).unwrap_or(u64::MAX);
        let mut fits_any = false;
        let mut has_fitting_fresh = false;
        let mut best_smaller_unblocked = 0usize;
        for (i, p) in session.path_li.iter().enumerate() {
          if !p.state.is_live() {
            continue;
          }
          let wire_mtu = usize::from(p.mtu).min(peer_mtu);
          if wire_mtu >= need {
            fits_any = true;
            if !p.is_stale(job.class, now_ns) {
              has_fitting_fresh = true;
            }
          } else if wire_mtu > HEADER_LEN + 1 + DATA_HEAD_LEN
            && rtx_tier(session, i, job.class, need_u64, esc, now, budget) != RtxTier::Blocked
          {
            best_smaller_unblocked = best_smaller_unblocked.max(wire_mtu);
          }
        }
        if best_smaller_unblocked > 0 && !has_fitting_fresh {
          split_target = Some((pos, best_smaller_unblocked));
        } else if !fits_any {
          let max_live = session
            .path_li
            .iter()
            .filter(|p| p.state.is_live())
            .map(|p| usize::from(p.mtu).min(peer_mtu))
            .max()
            .unwrap_or(0);
          if max_live > 0 {
            split_target = Some((pos, max_live));
          }
        }
      }
    }
    let Some((pos, path_id, tier)) = found else {
      if let Some((spos, max_wire)) = split_target
        && let Some((head, tail)) = session
          .rtx_li
          .get(spos)
          .and_then(|job| split_job(job, max_wire))
      {
        let _ = session.rtx_li.remove(spos);
        session.rtx_li.push_front(tail);
        session.rtx_li.push_front(head);
        continue;
      }
      return;
    };
    let Some(job) = session.rtx_li.remove(pos) else {
      return;
    };
    let is_ctl = job.class == StreamClass::Control;
    let need = HEADER_LEN + job.body.wire_len();
    let within_window = tier == RtxTier::InWindow;
    let conv = session.conv();
    let home_slot = job.home_slot;
    // Reuse the home wire seq only for the first repair attempt. If that copy
    // is lost too, retire the hole with a `SkipSeq` and take a fresh seq: the
    // reused entry leaves the flat ring and its loss detection then depends on
    // an inflated queue-inclusive RTT guard, which can strand a hole for good.
    // The slot check keeps a retired path's index (now a fresh identity) from
    // inheriting the old seq space.
    let reuse_seq = !job.fresh_seq
      && job.try_cnt <= 1
      && path_id == job.home
      && session.path_li[path_id].slot == home_slot;
    let (seq, slot, path_mtu) = {
      let path = &session.path_li[path_id];
      if reuse_seq {
        (job.orig_seq, path.slot, path.mtu)
      } else {
        (path.seq, path.slot, path.mtu)
      }
    };
    let max_wire = usize::from(path_mtu).min(usize::from(session.peer_mtu()));
    let retire = job.retire_orig && !reuse_seq;
    let can_inline_skip = retire && need + INLINE_SKIP_LEN <= max_wire;
    let (retained_body, immediate_skip) = if can_inline_skip {
      job.body.with_skip(SkipSeq {
        slot: home_slot,
        seq: job.orig_seq,
      })
    } else {
      let fallback = retire.then_some(SkipSeq {
        slot: home_slot,
        seq: job.orig_seq,
      });
      (job.body.clone(), fallback)
    };
    let body_wire_len = retained_body.wire_len();
    let wire_cap = HEADER_LEN + body_wire_len;
    let header = Header::new(job.kind, conv, seq).with_slot(slot);
    let size = wire_cap.min(u16::MAX as usize) as u16;
    let emitted = session
      .emit_encoded(path_id, wire_cap, false, now, txo, |w| {
        header.encode(w)?;
        retained_body.encode_into(w)
      })
      .is_some();
    if !emitted {
      session.rtx_li.push_front(job);
      return;
    }
    if let SentBody::Data {
      has_skip: true,
      skip_slot,
      skip_seq,
      ..
    } = &retained_body
    {
      session.note_skip_sent(SkipSeq {
        slot: *skip_slot,
        seq: *skip_seq,
      });
    }
    if !within_window {
      if is_ctl {
        ctl_escape += 1;
      } else {
        data_escape += 1;
      }
    }
    if let Some(skip) = immediate_skip {
      session.queue_skip(skip, now_ns);
    }
    if (reuse_seq || can_inline_skip)
      && let Some(hp) = session.path_li.get_mut(job.home)
      && hp.slot == home_slot
    {
      hp.mark_lost_retired(job.orig_seq, now_ns);
    }
    budget.spend(path_id, job.class, u64::from(size));
    session.retransmit_pkt_cnt = session.retransmit_pkt_cnt.saturating_add(1);
    if job.kind == PacketKind::Data {
      session.charge_wnd(u64::from(size));
    }
    let tail_clone = if job.kind == PacketKind::Data
      && job.try_cnt == 0
      && session.rtx_li.is_empty()
      && !session.has_pending(job.class)
      && !txo.blocked()
      && session.active_path_cnt() >= 2
      && session.peer_wnd_used <= 4 * u64::from(path_mtu)
      && session.peer_wnd_used < session.peer_wnd
      && session.path_li[path_id].lane_of(job.class).loss_ppm() > 0
    {
      Some(retained_body.clone())
    } else {
      None
    };
    let Some(path) = session.path_li.get_mut(path_id) else {
      return;
    };
    if !reuse_seq {
      let _ = path.next_seq();
    }
    path.lane_of_mut(job.class).on_sent_at(u64::from(size), now);
    path.track_sent_at(
      seq,
      SentPacket::new(job.kind, job.class, size, retained_body, now_ns)
        .with_reinject(job.try_cnt, reuse_seq),
      false,
    );
    if let Some(tail_body) = tail_clone {
      emit_tail_clone(
        session,
        txo,
        job.class,
        (path_id, SkipSeq { slot, seq }),
        tail_body,
        (now, now_ns),
        budget,
      );
    }
  }
}
