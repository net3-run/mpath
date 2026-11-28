use std::{
  mem,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_cc::MSS_BYTE;
use mpath_codec::Writer;

use super::{
  rx_seq::{RTX_CAP, build_ack_into},
  tx::{LaneBudget, TxOut, TxSink},
  tx_sched::{ReinjectReq, RtxTier, best_path, reinject_path, rtx_tier},
};
use crate::{
  class::StreamClass,
  config::MTU_MIN,
  fec::{FEC_MAX_PARITY, FecParityFrame},
  path::{INLINE_SKIP_LEN, PathState, SentBody, SentPacket},
  session::{MpSession, RtxJob},
  wire::{AckFrame, DATA_HEAD_LEN, FLAG_FIN, HEADER_LEN, Header, PacketKind, SkipSeq},
};

const TX_PKT_MAX: usize = 256;
pub(crate) const RTX_CTL_ESCAPE_MAX: usize = 2;
pub(crate) const RTX_DATA_ESCAPE_MAX: usize = 1;
const PTO_COLLECT_PER_PATH: usize = 32;
const DEADLINE_CLONE_MAX: usize = 2;
const RTX_PEEK_MAX: usize = 8;
const ACK_RESERVE: usize = 48;

/// Appends a piggybacked ACK when one is due, rewinding the writer if it does
/// not fit in the budget left by the data frame.
///
/// Returns whether the ACK was written; callers must only report it as sent in
/// that case so the receive path keeps retrying.
#[inline]
fn write_piggyback_ack(w: &mut Writer<'_>, ack: Option<&AckFrame>) -> bool {
  let Some(ack) = ack else {
    return false;
  };
  let saved = w.position();
  if w.u8(PacketKind::Ack.to_u8()).is_ok() && ack.encode(w).is_ok() {
    return true;
  }
  w.rewind(saved);
  false
}

/// Moves the shared ACK scratch out of `session`, rebuilds it for `path_id`,
/// and reports whether it carries holes. The caller must give the frame back
/// with `session.sc.ack1 = ack` after encoding so its buffers are reused.
#[inline]
fn take_built_ack(
  session: &mut MpSession,
  path_id: usize,
  now: Instant,
  due: bool,
) -> (Option<AckFrame>, bool) {
  if !due {
    return (None, false);
  }
  let mut ack = mem::take(&mut session.sc.ack1);
  build_ack_into(session, path_id, now, &mut ack);
  let has_holes = ack.gap_bitmap != 0 || ack.nack_cnt > 0;
  (Some(ack), has_holes)
}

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
      if sent.is_unreliable() {
        let slot = session.path_li.get(path_id).map_or(0, |p| p.slot);
        session.queue_skip(SkipSeq { slot, seq: victim }, now_ns);
        continue;
      }
      if sent.kind == PacketKind::Data {
        session.credit_wnd(u64::from(sent.size));
        if let Some(path) = session.path_li.get_mut(path_id) {
          path.record_data_loss(sent.size, sent.sent_ns, now_ns);
          if let Some(enc) = path.fec_enc.as_mut() {
            enc.on_loss_signal();
          }
          data_lost = true;
        }
      }
      session.rtx_li.push_back(RtxJob {
        kind: sent.kind,
        class: sent.class,
        body: sent.body,
        try_cnt: sent.reinject.saturating_add(1),
        home: path_id,
        orig_seq: victim,
        fresh_seq: false,
        retire_orig: true,
      });
    }
    if data_lost && let Some(path) = session.path_li.get_mut(path_id) {
      path.poll_blackhole(now_ns);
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
    if let Some((orig_seq, kind, class, body, _size)) =
      path.flight.take_deadline_victim(now_ns, threshold_ns)
    {
      session.rtx_li.push_back(RtxJob {
        kind,
        class,
        body,
        try_cnt: 1,
        home: path_id,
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
    let mut found: Option<(usize, usize)> = None;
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
      if let Some(path_id) = reinject_path(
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
        found = Some((pos, path_id));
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
    let Some((pos, path_id)) = found else {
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
    let need_u64 = u64::try_from(need).unwrap_or(u64::MAX);
    let Some(p) = session.path_li.get(path_id) else {
      session.rtx_li.push_front(job);
      return;
    };
    let lane = p.lane_of(job.class);
    let d = lane.decision(now);
    let headroom = d.cwnd.saturating_sub(d.inflight);
    let within_window = headroom >= need_u64;
    if is_ctl {
      if !within_window && ctl_escape >= RTX_CTL_ESCAPE_MAX {
        session.rtx_li.push_front(job);
        return;
      }
    } else if within_window {
      let floor = u64::try_from(session.path_payload_budget(path_id))
        .unwrap_or(0)
        .max(1);
      if budget.avail(session, path_id, job.class, now) < need_u64.min(floor) {
        session.rtx_li.push_front(job);
        return;
      }
    } else if data_escape >= RTX_DATA_ESCAPE_MAX
      || (d.inflight >= d.cwnd.saturating_add(MSS_BYTE) && d.inflight > 0)
    {
      session.rtx_li.push_front(job);
      return;
    }
    let conv = session.conv();
    let home_slot = session.path_li.get(job.home).map_or(0, |p| p.slot);
    // Reuse the home wire seq only for the first repair attempt. If that copy
    // is lost too, retire the hole with a `SkipSeq` and take a fresh seq: the
    // reused entry leaves the flat ring and its loss detection then depends on
    // an inflated queue-inclusive RTT guard, which can strand a hole for good.
    let reuse_seq = !job.fresh_seq && job.try_cnt <= 1 && path_id == job.home;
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

pub(crate) fn flush_dgram<S: TxSink>(
  session: &mut MpSession,
  txo: &mut TxOut<S>,
  now: Instant,
  now_ns: u64,
  budget: &mut LaneBudget,
) {
  if !session.is_active() || session.pending_dgram.is_empty() {
    return;
  }
  let max_live_mtu = session
    .path_li
    .iter()
    .filter(|p| p.state.is_live())
    .map(|p| usize::from(p.mtu).min(usize::from(session.peer_mtu())))
    .max()
    .unwrap_or(0);
  for _ in 0..TX_PKT_MAX {
    if txo.blocked() {
      return;
    }
    let Some(data) = session.pending_dgram.front() else {
      return;
    };
    let body_len = 3 + data.len();
    let need = HEADER_LEN + body_len;
    if max_live_mtu > 0 && max_live_mtu < need {
      session.pending_dgram.pop_front();
      continue;
    }
    let Some(path_id) = best_path(
      session,
      StreamClass::Control,
      need,
      now,
      now_ns,
      budget,
      false,
    ) else {
      return;
    };
    let path_mtu = usize::from(session.path_li[path_id].mtu).min(usize::from(session.peer_mtu()));
    if path_mtu < need {
      session.pending_dgram.pop_front();
      continue;
    }
    let Some(data) = session.pending_dgram.pop_front() else {
      return;
    };
    let Ok(len_u16) = u16::try_from(data.len()) else {
      continue;
    };
    let has_ack = session.path_li[path_id].rcv.ack_due && path_mtu >= need + ACK_RESERVE;
    let (ack_ref, ack_has_holes) = take_built_ack(session, path_id, now, has_ack);
    let wire_cap = if has_ack {
      (need + ACK_RESERVE).min(path_mtu)
    } else {
      need
    };
    let conv = session.conv();
    let (seq, slot) = {
      let path = &session.path_li[path_id];
      (path.seq, path.slot)
    };
    let header = Header::new(PacketKind::Datagram, conv, seq).with_slot(slot);
    let mut encoded_ack = false;
    let emitted = session
      .emit_encoded(path_id, wire_cap, false, now, txo, |w| {
        header.encode(w)?;
        w.u8(PacketKind::Datagram.to_u8())?;
        w.u16_be(len_u16)?;
        w.buf(&data)?;
        encoded_ack = write_piggyback_ack(w, ack_ref.as_ref());
        Ok(())
      })
      .is_some();
    if let Some(ack) = ack_ref {
      session.sc.ack1 = ack;
    }
    if !emitted {
      session.pending_dgram.push_front(data);
      return;
    }
    let _ = session.path_li[path_id].next_seq();
    if encoded_ack {
      session.note_ack_sent(path_id, ack_has_holes, now_ns);
    }
    let size = need.min(u16::MAX as usize) as u16;
    if let Some(path) = session.path_li.get_mut(path_id) {
      path.spend_ctl(u64::try_from(body_len).unwrap_or(0));
      path
        .lane_of_mut(StreamClass::Control)
        .on_sent_at(u64::from(size), now);
      path.track_sent_at(
        seq,
        SentPacket::new(
          PacketKind::Datagram,
          StreamClass::Control,
          size,
          SentBody::Raw(Bytes::new()),
          now_ns,
        )
        .with_unreliable(),
        false,
      );
    }
  }
}

pub(crate) fn flush_data<S: TxSink>(
  session: &mut MpSession,
  txo: &mut TxOut<S>,
  now: Instant,
  now_ns: u64,
  budget: &mut LaneBudget,
) {
  if !session.is_active() {
    return;
  }
  for _ in 0..TX_PKT_MAX {
    if txo.blocked() {
      return;
    }
    let floor = session.smooth_starved(now);
    let sent = (floor && send_lane(session, txo, StreamClass::Smooth, now, now_ns, budget))
      || send_lane(session, txo, StreamClass::Control, now, now_ns, budget)
      || send_lane(session, txo, StreamClass::Highspeed, now, now_ns, budget)
      || (!floor && send_lane(session, txo, StreamClass::Smooth, now, now_ns, budget));
    if !sent {
      return;
    }
  }
}

fn send_lane<S: TxSink>(
  session: &mut MpSession,
  txo: &mut TxOut<S>,
  class: StreamClass,
  now: Instant,
  now_ns: u64,
  budget: &mut LaneBudget,
) -> bool {
  if session.peer_wnd_used >= session.peer_wnd || !session.has_pending(class) {
    return false;
  }
  let need = HEADER_LEN + DATA_HEAD_LEN + ACK_RESERVE;
  let (path_id, unordered_only) = match best_path(session, class, need, now, now_ns, budget, false)
  {
    Some(id) => (id, false),
    None if class != StreamClass::Control && session.has_unordered_pending(class) => {
      let Some(id) = best_path(session, class, need, now, now_ns, budget, true) else {
        return false;
      };
      (id, true)
    }
    None => return false,
  };
  let payload_budget = session.path_payload_budget(path_id);
  let mss_floor = u64::try_from(payload_budget).unwrap_or(u64::MAX);
  if budget.avail(session, path_id, class, now) < mss_floor {
    return false;
  }
  if class == StreamClass::Control {
    let max_need = u64::try_from(DATA_HEAD_LEN + payload_budget).unwrap_or(u64::MAX);
    if !session.path_li[path_id].ctl_afford(max_need) {
      return false;
    }
  }
  let frag = if unordered_only {
    session.poll_unordered_stream_frag(class, payload_budget)
  } else {
    session.poll_stream_frag(class, payload_budget)
  };
  let Some((stream_id, msg_seq, offset, msg_len, payload, flag)) = frag else {
    return false;
  };
  let conv = session.conv();
  let payload_len = payload.len();
  let sent_body = SentBody::Data {
    stream_id,
    msg_seq,
    frag_offset: offset,
    msg_len,
    flags: flag,
    skip_slot: 0,
    skip_seq: 0,
    has_skip: false,
    payload,
  };
  let data_body_len = sent_body.wire_len();
  let mtu_body_cap = usize::from(session.path_li[path_id].mtu)
    .min(usize::from(session.peer_mtu()))
    .saturating_sub(HEADER_LEN)
    .max(data_body_len);
  let wire_cap = HEADER_LEN + (data_body_len + ACK_RESERVE).min(mtu_body_cap);
  let has_ack = session.path_li[path_id].rcv.ack_due
    && (payload_len < payload_budget || !session.has_pending(class));
  let (ack_ref, ack_has_holes) = take_built_ack(session, path_id, now, has_ack);
  let (seq, slot) = {
    let path = &session.path_li[path_id];
    (path.seq, path.slot)
  };
  let header = Header::new(PacketKind::Data, conv, seq).with_slot(slot);
  let mut encoded_ack = false;
  let emitted = session
    .emit_encoded(path_id, wire_cap, false, now, txo, |w| {
      header.encode(w)?;
      sent_body.encode_into(w)?;
      encoded_ack = write_piggyback_ack(w, ack_ref.as_ref());
      Ok(())
    })
    .is_some();

  if let Some(ack) = ack_ref {
    session.sc.ack1 = ack;
  }
  if !emitted {
    session.rtx_li.push_back(RtxJob {
      kind: PacketKind::Data,
      class,
      body: sent_body,
      try_cnt: 0,
      home: path_id,
      orig_seq: 0,
      fresh_seq: true,
      retire_orig: false,
    });
    return false;
  }
  let _ = session.path_li[path_id].next_seq();
  if encoded_ack {
    session.note_ack_sent(path_id, ack_has_holes, now_ns);
  }
  let is_fin = (flag & FLAG_FIN) != 0;
  let stream_empty = session.stream_queue_empty(stream_id);
  let path_lossy = session.path_li[path_id].lane_of(class).loss_ppm() > 0;
  let is_tail = is_fin
    || (class == StreamClass::Control && stream_empty)
    || (path_lossy
      && stream_empty
      && session.peer_wnd_used <= 4 * u64::from(session.path_li[path_id].mtu));
  let tail_clone = if is_tail && session.active_path_cnt() >= 2 {
    Some(sent_body.clone())
  } else {
    None
  };
  let size = (HEADER_LEN + data_body_len).min(u16::MAX as usize) as u16;
  budget.spend(
    path_id,
    class,
    (HEADER_LEN + DATA_HEAD_LEN + 1 + payload_len) as u64,
  );
  if class == StreamClass::Smooth {
    session.note_smooth_tx(now);
  }
  session.charge_wnd(u64::from(size));

  let app_limited = {
    let path = &session.path_li[path_id];
    let lane = path.lane_of(class);
    let pending = session.total_tx_queued_byte;
    session.rtx_li.is_empty()
      && pending <= 4 * u64::from(size)
      && u64::from(size)
        .saturating_add(lane.inflight())
        .saturating_add(pending)
        < lane.cwnd()
  };
  let mut fec_parity: [Option<FecParityFrame>; FEC_MAX_PARITY] = [None, None];
  let mut fec_emitted_cnt = 0usize;
  if session.path_li[path_id].fec_enc.is_some() {
    let mut fec_buf = mem::take(&mut session.sc.fec_scratch);
    if fec_buf.len() < data_body_len {
      fec_buf.resize(data_body_len, 0);
    }
    let wrote_ok = {
      let mut w = Writer::new(&mut fec_buf[..data_body_len]);
      sent_body.encode_into(&mut w).is_ok()
    };
    if wrote_ok && let Some(enc) = session.path_li[path_id].fec_enc.as_mut() {
      // Pick up the peer feedback ladder at a block boundary (no-op mid-block).
      enc.apply_ratio();
      let full = enc.push_data(seq, &fec_buf[..data_body_len]);
      let tail_flush = !full && (is_fin || app_limited) && enc.pending_cnt() >= 2;
      if full || tail_flush {
        fec_emitted_cnt = enc.flush(&mut fec_parity);
      }
    }
    session.sc.fec_scratch = fec_buf;
  }

  let ctl_spend = u64::try_from(DATA_HEAD_LEN + payload_len).unwrap_or(0);
  if let Some(path) = session.path_li.get_mut(path_id) {
    if class == StreamClass::Control {
      path.spend_ctl(ctl_spend);
    }
    path.lane_of_mut(class).on_sent_at(u64::from(size), now);
    path.track_sent_at(
      seq,
      SentPacket::new(PacketKind::Data, class, size, sent_body, now_ns),
      app_limited,
    );
  }
  if fec_emitted_cnt > 0 {
    for parity in fec_parity.iter().take(fec_emitted_cnt).flatten() {
      if txo.blocked() {
        break;
      }
      let p_cap = HEADER_LEN + 1 + parity.encoded_len();
      // Parity shares the data lane's burst budget and pacing debt so it can
      // never exceed the policed rate, but it stays out of the flight table:
      // it is not ack-eliciting and must not shrink the congestion window.
      // Parity never consumes a reliable wire seq: seq 0 keeps it out of the
      // receiver's cumulative `una`, so it cannot leak a permanent SACK hole.
      let p_hdr = Header::new(PacketKind::FecParity, conv, 0).with_slot(slot);
      let emitted = session.emit_encoded(path_id, p_cap, false, now, txo, |w| {
        p_hdr.encode(w)?;
        w.u8(PacketKind::FecParity.to_u8())?;
        parity.encode(w)
      });
      if let Some((len, _)) = emitted {
        let spent = u64::try_from(len).unwrap_or(u64::MAX);
        budget.spend(path_id, class, spent);
        session.path_li[path_id]
          .lane_of_mut(class)
          .on_overhead_at(spent, now);
      }
    }
  }
  session.try_reclaim_stream(stream_id);
  if let Some(tail_body) = tail_clone
    && !txo.blocked()
    && session.peer_wnd_used < session.peer_wnd
  {
    emit_tail_clone(
      session,
      txo,
      class,
      (path_id, SkipSeq { slot, seq }),
      tail_body,
      (now, now_ns),
      budget,
    );
  }
  true
}

fn emit_tail_clone<S: TxSink>(
  session: &mut MpSession,
  txo: &mut TxOut<S>,
  class: StreamClass,
  orig: (usize, SkipSeq),
  tail_body: SentBody,
  clock: (Instant, u64),
  budget: &mut LaneBudget,
) {
  let (now, now_ns) = clock;
  let (path_id, skip) = orig;
  let alt_wire_cap = HEADER_LEN + tail_body.wire_len();
  let Some(alt_id) = reinject_path(
    session,
    ReinjectReq {
      class,
      need: alt_wire_cap,
      home: path_id,
      try_cnt: 0,
      escape: RTX_DATA_ESCAPE_MAX,
    },
    now,
    now_ns,
    budget,
  ) else {
    return;
  };
  if alt_id == path_id {
    return;
  }
  let alt_size = alt_wire_cap.min(u16::MAX as usize) as u16;
  let alt_fits = match (session.path_li.get(path_id), session.path_li.get(alt_id)) {
    (Some(home), Some(alt)) if alt.state == PathState::Active && !alt.reliable => {
      let home_srtt = home.sensor.srtt();
      let alt_srtt = alt.sensor.srtt();
      let srtt_ok =
        home_srtt.is_zero() || alt_srtt.is_zero() || alt_srtt <= home_srtt.saturating_mul(2);
      let d = alt.lane_of(class).decision(now);
      srtt_ok && d.cwnd.saturating_sub(d.inflight) >= u64::from(alt_size)
    }
    _ => false,
  };
  if !alt_fits {
    return;
  }
  let conv = session.conv();
  let (alt_seq, alt_slot) = {
    let alt = &session.path_li[alt_id];
    (alt.seq, alt.slot)
  };
  let alt_hdr = Header::new(PacketKind::Data, conv, alt_seq).with_slot(alt_slot);
  if session
    .emit_encoded(alt_id, alt_wire_cap, false, now, txo, |w| {
      alt_hdr.encode(w)?;
      tail_body.encode_into(w)
    })
    .is_some()
  {
    budget.spend(alt_id, class, u64::from(alt_size));
    session.charge_wnd(u64::from(alt_size));
    if let Some(alt_path) = session.path_li.get_mut(alt_id) {
      let _ = alt_path.next_seq();
      alt_path
        .lane_of_mut(class)
        .on_sent_at(u64::from(alt_size), now);
      alt_path.track_sent_at(
        alt_seq,
        SentPacket::new(PacketKind::Data, class, alt_size, tail_body, now_ns).with_tail_clone(skip),
        false,
      );
    }
  }
}
