use std::time::{Duration, Instant};

use mpath_cc::MSS_BYTE;

use super::{
  rx_seq::{RTX_CAP, build_ack_into},
  tx::{LaneBudget, TxOut, TxSink},
  tx_sched::{ReinjectReq, best_path, reinject_path},
};
use crate::{
  class::StreamClass,
  path::{INLINE_SKIP_LEN, PathState, SentBody, SentPacket},
  session::{MpSession, RtxJob},
  wire::{AckFrame, DATA_HEAD_LEN, FLAG_FIN, HEADER_LEN, Header, PacketKind, SkipSeq},
};

/// Datagrams one `poll_transmit` may pump, bounding CPU per call.
const TX_PKT_MAX: usize = 256;
/// Window-bypassing control reinjections allowed per transmit call.
pub(crate) const RTX_CTL_ESCAPE_MAX: usize = 2;
/// Window-bypassing data reinjections allowed per transmit call when close to `cwnd`.
pub(crate) const RTX_DATA_ESCAPE_MAX: usize = 1;
/// Max PTO-expired victims moved into `rtx_li` per path and transmit call.
const PTO_COLLECT_PER_PATH: usize = 8;
/// Floor PTO so zero-RTT handshakes still retransmit.
const PTO_MIN: Duration = Duration::from_millis(20);
/// Ceiling PTO so srtt pollution from a queue collapse never stalls repair
/// for tens of seconds.
const PTO_MAX: Duration = Duration::from_secs(3);
/// Budget headroom reserved in the datagram for a piggybacked ack.
const ACK_RESERVE: usize = 72;

/// Moves PTO-expired packets into the reinject queue in O(1) when none expired.
pub(crate) fn collect_pto(session: &mut MpSession, now: Instant) {
  for path_id in 0..session.path_li.len() {
    if session.rtx_li.len() >= RTX_CAP {
      return;
    }
    let mut victim_li = [0u32; PTO_COLLECT_PER_PATH];
    let (cnt, persistent) = {
      let Some(path) = session.path_li.get(path_id) else {
        continue;
      };
      if path.reliable || path.flight.is_empty() {
        continue;
      }
      let pto_high = path.lane[0].pto().clamp(PTO_MIN, PTO_MAX);
      let pto_smooth = path.lane[1].pto().clamp(PTO_MIN, PTO_MAX);
      path
        .flight
        .collect_pto_victims(now, pto_high, pto_smooth, &mut victim_li)
    };
    let mut full_lost = false;
    for &victim in &victim_li[..cnt] {
      if session.rtx_li.len() >= RTX_CAP {
        return;
      }
      let Some(sent) = session
        .path_li
        .get_mut(path_id)
        .and_then(|p| p.loss_take(victim, persistent, now))
      else {
        continue;
      };
      if sent.kind == PacketKind::Data {
        session.credit_wnd(u64::from(sent.size));
        full_lost |= session
          .path_li
          .get(path_id)
          .is_some_and(|p| p.is_full_size(sent.size));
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
    if full_lost {
      let ceiling = session
        .cfg
        .mtu_clamped(session.cfg.mtu_max)
        .min(session.peer_mtu());
      if let Some(path) = session.path_li.get_mut(path_id) {
        path.note_blackhole(now, ceiling);
      }
    }
  }
}

/// Splits an oversized retained data body into two fragments that fit the
/// largest active path budget.
///
/// A PMTUD blackhole step-down can shrink every path below the size of a packet
/// already in flight. Re-fragmenting the retained body (zero-copy slices of the
/// same `Bytes`) lets the receiver reassemble the original block instead of the
/// reinjection queue wedging on a body no path can carry.
fn split_job(session: &MpSession, job: &RtxJob) -> Option<(RtxJob, RtxJob)> {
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
  let peer_mtu = usize::from(session.peer_mtu());
  let max_wire = session
    .path_li
    .iter()
    .filter(|p| p.state == PathState::Active)
    .map(|p| usize::from(p.mtu).min(peer_mtu))
    .max()?;
  // Worst-case overhead keeps both halves inside the budget even when the
  // first one still carries an inline `SkipSeq`.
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
    // An embedded skip already retires the original; otherwise the head half
    // has to carry the retirement for the lost datagram.
    retire_orig: job.retire_orig && !*has_skip,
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

/// Reinjection: newest job first onto the healthiest active path. A bounded
/// escape quota may bypass the congestion window: reinjected bytes replace
/// losses whose loss events already deflated the window, so the excursion is
/// net-zero and breaks the blocked-window gridlock.
pub(crate) fn flush_rtx<S: TxSink>(
  session: &mut MpSession,
  txo: &mut TxOut<S>,
  now: Instant,
  budget: &mut LaneBudget,
) {
  let mut ctl_escape = 0usize;
  let mut data_escape = 0usize;
  while !txo.blocked() {
    let Some(job) = session.rtx_li.pop_front() else {
      return;
    };
    let is_ctl = job.class == StreamClass::Control;
    let esc = if is_ctl { ctl_escape } else { data_escape };
    let need = HEADER_LEN + job.body.wire_len();
    let picked = reinject_path(
      session,
      ReinjectReq {
        class: job.class,
        need,
        home: job.home,
        try_cnt: job.try_cnt,
        escape: esc,
      },
      now,
      budget,
    );
    let Some(path_id) = picked else {
      // A PMTUD step-down can leave a retained body larger than every path's
      // budget. Splitting it keeps the hole repairable instead of stalling the
      // reinjection queue forever; a body that still fits somewhere is simply
      // waiting for window or pacing room and must not be fragmented.
      let peer_mtu = usize::from(session.peer_mtu());
      let fits_any = session
        .path_li
        .iter()
        .any(|p| p.state == PathState::Active && usize::from(p.mtu).min(peer_mtu) >= need);
      if !fits_any && let Some((head, tail)) = split_job(session, &job) {
        session.rtx_li.push_front(tail);
        session.rtx_li.push_front(head);
        continue;
      }
      session.rtx_li.push_front(job);
      return;
    };
    let need_u64 = u64::try_from(need).unwrap_or(u64::MAX);
    let Some(p) = session.path_li.get(path_id) else {
      session.rtx_li.push_front(job);
      return;
    };
    let lane = p.lane_of(job.class);
    let d = lane.decision(now);
    let headroom = d.cwnd.saturating_sub(d.inflight);
    let pacing_ready = lane.pacing_wait_for(need_u64, now).is_zero();
    let within_window = headroom >= need_u64;
    if is_ctl {
      if !within_window && ctl_escape >= RTX_CTL_ESCAPE_MAX {
        session.rtx_li.push_front(job);
        return;
      }
    } else if within_window {
      if !pacing_ready || budget.avail(session, path_id, job.class, now) < need_u64 {
        session.rtx_li.push_front(job);
        return;
      }
    } else if !pacing_ready
      || data_escape >= RTX_DATA_ESCAPE_MAX
      || (d.inflight >= d.cwnd.saturating_add(MSS_BYTE) && d.inflight > 0)
    {
      session.rtx_li.push_front(job);
      return;
    }
    let ts = session.ts_us(now);
    let conv = session.conv();
    let home_slot = session.path_li.get(job.home).map_or(0, |p| p.slot);
    // A split fragment reuses the home path's seq only when explicitly allowed.
    let reuse_seq = !job.fresh_seq && path_id == job.home;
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
    let header = Header::new(job.kind, conv, seq, ts).with_slot(slot);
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
    if !within_window {
      if is_ctl {
        ctl_escape += 1;
      } else {
        data_escape += 1;
      }
    }
    if let Some(skip) = immediate_skip {
      session.queue_skip(skip);
    }
    budget.spend(path_id, job.class, u64::from(size));
    session.retransmit_pkt_cnt = session.retransmit_pkt_cnt.saturating_add(1);
    if job.kind == PacketKind::Data {
      session.charge_wnd(u64::from(size));
    }
    let tail_clone = if job.kind == PacketKind::Data
      && session.rtx_li.is_empty()
      && !session.has_pending(job.class)
      && !txo.blocked()
      && session.active_path_cnt() >= 2
      && session.peer_wnd_used <= 4 * u64::from(path_mtu)
      && session.peer_wnd_used < session.peer_wnd
      && session.path_li[path_id]
        .lane_of(job.class)
        .snapshot()
        .loss_ppm
        > 0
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
    path.track_sent(
      seq,
      SentPacket::new(job.kind, job.class, size, retained_body, now, ts)
        .with_reinject(job.try_cnt, reuse_seq),
    );
    if let Some(tail_body) = tail_clone {
      emit_tail_clone(
        session,
        txo,
        job.class,
        (path_id, SkipSeq { slot, seq }),
        tail_body,
        now,
        budget,
      );
    }
  }
}

/// Fresh data, strict `Control > Highspeed > Smooth` priority with the
/// anti-starvation floor for `Smooth`.
pub(crate) fn flush_data<S: TxSink>(
  session: &mut MpSession,
  txo: &mut TxOut<S>,
  now: Instant,
  budget: &mut LaneBudget,
) {
  if !session.is_active() {
    return;
  }
  for _ in 0..TX_PKT_MAX {
    if txo.blocked() {
      return;
    }
    // The smooth floor preempts one slot when starved past its budget.
    let floor = session.smooth_starved(now);
    let sent = (floor && send_lane(session, txo, StreamClass::Smooth, now, budget))
      || send_lane(session, txo, StreamClass::Control, now, budget)
      || send_lane(session, txo, StreamClass::Highspeed, now, budget)
      || (!floor && send_lane(session, txo, StreamClass::Smooth, now, budget));
    if !sent {
      return;
    }
  }
}

/// Per-path payload budget: datagram minus header, frame tag, data head, and inline SkipSeq slack.
fn payload_floor(session: &MpSession, path_id: usize) -> usize {
  session.path_li.get(path_id).map_or(0, |_| {
    usize::from(session.min_active_mtu())
      .saturating_sub(HEADER_LEN + DATA_HEAD_LEN + 1 + INLINE_SKIP_LEN)
  })
}

/// Sends one datagram from any stream of `class` with single-pass zero-copy encoding.
fn send_lane<S: TxSink>(
  session: &mut MpSession,
  txo: &mut TxOut<S>,
  class: StreamClass,
  now: Instant,
  budget: &mut LaneBudget,
) -> bool {
  if session.peer_wnd_used >= session.peer_wnd || !session.has_pending(class) {
    return false;
  }
  let Some(path_id) = best_path(
    session,
    class,
    HEADER_LEN + DATA_HEAD_LEN + ACK_RESERVE,
    now,
    budget,
  ) else {
    return false;
  };
  let payload_budget = payload_floor(session, path_id);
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
  let Some((stream_id, msg_seq, offset, msg_len, payload, flag)) =
    session.poll_stream_frag(class, payload_budget)
  else {
    return false;
  };
  let ts = session.ts_us(now);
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
  let mut ack = AckFrame::new(0, 0, 0);
  let has_ack = session.path_li[path_id].rcv.ack_due;
  if has_ack {
    build_ack_into(session, path_id, now, &mut ack);
  }
  let (seq, slot) = {
    let path = &session.path_li[path_id];
    (path.seq, path.slot)
  };
  let header = Header::new(PacketKind::Data, conv, seq, ts).with_slot(slot);
  let mut encoded_ack = false;
  let ack_has_holes = has_ack && (ack.gap_bitmap != 0 || ack.nack_cnt > 0);
  let emitted = session
    .emit_encoded(path_id, wire_cap, false, now, txo, |w| {
      header.encode(w)?;
      sent_body.encode_into(w)?;
      if has_ack {
        let saved = w.position();
        if w.u8(PacketKind::Ack.to_u8()).is_ok() && ack.encode(w).is_ok() {
          encoded_ack = true;
        } else {
          w.rewind(saved);
        }
      }
      Ok(())
    })
    .is_some();

  if !emitted {
    let orig_seq = session.path_li[path_id].next_seq();
    session.rtx_li.push_back(RtxJob {
      kind: PacketKind::Data,
      class,
      body: sent_body,
      try_cnt: 0,
      home: path_id,
      orig_seq,
      fresh_seq: false,
      retire_orig: true,
    });
    return false;
  }
  let _ = session.path_li[path_id].next_seq();
  if encoded_ack {
    session.note_ack_sent(path_id, ack_has_holes, now);
  }
  let is_fin = (flag & FLAG_FIN) != 0;
  let path_lossy = session.path_li[path_id].lane_of(class).snapshot().loss_ppm > 0;
  let is_tail = is_fin
    || (class == StreamClass::Control && session.stream_queue_empty(stream_id))
    || (path_lossy
      && session.stream_queue_empty(stream_id)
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
  let ctl_spend = u64::try_from(DATA_HEAD_LEN + payload_len).unwrap_or(0);
  if let Some(path) = session.path_li.get_mut(path_id) {
    if class == StreamClass::Control {
      path.spend_ctl(ctl_spend);
    }
    path.lane_of_mut(class).on_sent_at(u64::from(size), now);
    path.track_sent(
      seq,
      SentPacket::new(PacketKind::Data, class, size, sent_body, now, ts),
    );
  }
  session.try_reclaim_stream(stream_id);
  // Opportunistic zero-FEC tail clone over a second active path eliminates tail PTO stalls.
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
      now,
      budget,
    );
  }
  true
}

/// Emits one best-effort tail clone onto a second active path to cut tail PTO latency.
fn emit_tail_clone<S: TxSink>(
  session: &mut MpSession,
  txo: &mut TxOut<S>,
  class: StreamClass,
  orig: (usize, SkipSeq),
  tail_body: SentBody,
  now: Instant,
  budget: &mut LaneBudget,
) {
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
    budget,
  ) else {
    return;
  };
  if alt_id == path_id {
    return;
  }
  let alt_size = alt_wire_cap.min(u16::MAX as usize) as u16;
  let alt_fits = session.path_li.get(alt_id).is_some_and(|alt| {
    let d = alt.lane_of(class).decision(now);
    d.cwnd.saturating_sub(d.inflight) >= u64::from(alt_size)
  });
  if !alt_fits {
    return;
  }
  let ts = session.ts_us(now);
  let conv = session.conv();
  let (alt_seq, alt_slot) = {
    let alt = &session.path_li[alt_id];
    (alt.seq, alt.slot)
  };
  let alt_hdr = Header::new(PacketKind::Data, conv, alt_seq, ts).with_slot(alt_slot);
  if session
    .emit_encoded(alt_id, alt_wire_cap, false, now, txo, |w| {
      alt_hdr.encode(w)?;
      tail_body.encode_into(w)
    })
    .is_some()
  {
    session.charge_wnd(u64::from(alt_size));
    if let Some(alt_path) = session.path_li.get_mut(alt_id) {
      let _ = alt_path.next_seq();
      alt_path
        .lane_of_mut(class)
        .on_sent_at(u64::from(alt_size), now);
      alt_path.track_sent(
        alt_seq,
        SentPacket::new(PacketKind::Data, class, alt_size, tail_body, now, ts)
          .with_tail_clone(skip),
      );
    }
  }
}
