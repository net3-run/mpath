use std::{mem, time::Instant};

use mpath_codec::Writer;

use super::{
  RTX_DATA_ESCAPE_MAX, TX_PKT_MAX,
  ack::{ACK_RESERVE, take_built_ack, write_piggyback_ack},
};
use crate::{
  class::StreamClass,
  fec::{FEC_MAX_PARITY, FecParityFrame},
  path::{PathState, SentBody, SentPacket},
  session::{
    MpSession, RtxJob,
    tx::{LaneBudget, TxOut, TxSink},
    tx_sched::{PathPick, ReinjectReq, best_path, reinject_path},
  },
  wire::{DATA_HEAD_LEN, FLAG_FIN, HEADER_LEN, Header, PacketKind, SkipSeq},
};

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
  let (path_id, unordered_only) = match best_path(
    session,
    PathPick {
      class,
      need,
      min_mtu: 0,
      allow_hol: false,
    },
    now,
    now_ns,
    budget,
  ) {
    Some(id) => (id, false),
    None if class != StreamClass::Control && session.has_unordered_pending(class) => {
      let Some(id) = best_path(
        session,
        PathPick {
          class,
          need,
          min_mtu: 0,
          allow_hol: true,
        },
        now,
        now_ns,
        budget,
      ) else {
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
      home_slot: slot,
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
  budget.spend(path_id, class, u64::from(size));
  if class == StreamClass::Smooth {
    session.note_smooth_tx(now);
  }
  session.charge_wnd(u64::from(size));

  let app_limited = {
    let path = &session.path_li[path_id];
    let lane = path.lane_of(class);
    let pending = session.pending_tx_byte(class);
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

#[expect(
  clippy::too_many_arguments,
  reason = "flat reinjection hot path keeps per-packet state explicit"
)]
pub(super) fn emit_tail_clone<S: TxSink>(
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
  let Some((alt_id, _)) = reinject_path(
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
