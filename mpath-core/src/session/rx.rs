use std::{mem, time::Instant};

use bytes::Bytes;
use mpath_codec::Reader;
use mpath_link::{ECN_CE, ECN_ECT0, ECN_ECT1};

use super::rx_seq::{on_ack, on_skip_seq, record_seq};
use crate::{
  error::{Error, Result},
  fec::FecParityFrame,
  path::{LinkPath, PathState, UNSET_NS},
  session::{MpSession, Role, SessionState},
  wire::{
    AckFrame, DataFrame, Frame, HEADER_LEN, Header, PING_ECHO_BIT, PacketKind, SkipSeq,
    decode_frames,
  },
};

/// Minimum ack-interval for delivery-rate sampling.
pub(crate) const RATE_MIN_DT_NS: u64 = 10_000_000;
/// NACK early trigger: holes are pushed after this many out-of-order pkts.
pub(crate) const OOO_NACK_RUN: u8 = 2;
/// Wire tag for trailing `SkipSeq` frames inside `Data` / `Ack` datagrams.
const TAG_SKIP_SEQ: u8 = 10;

/// Receive entry point of the sans-I/O core (`raw_bytes` enables zero-copy `DataFrame` slicing).
pub(crate) fn on_datagram(
  session: &mut MpSession,
  path_id: usize,
  data: &[u8],
  raw_bytes: Option<&Bytes>,
  ecn: u8,
  now: Instant,
) -> Result<usize> {
  if path_id >= session.path_li.len() || data.len() < HEADER_LEN {
    return Ok(0);
  }
  let mut reader = Reader::new(data);
  let header = Header::decode(&mut reader)?;
  match session.state() {
    SessionState::Closed(_) => return Ok(0),
    SessionState::Handshaking => {
      let expect = match session.role() {
        Role::Client => PacketKind::HelloAck,
        Role::Server => PacketKind::Hello,
      };
      if header.kind != expect {
        return Ok(0);
      }
    }
    SessionState::Active => {
      if header.kind == PacketKind::Hello && session.role() == Role::Server {
        // Duplicate Hello from another path or after a lost HelloAck carries conv_id = 0.
      } else if header.conv_id != session.conv() {
        return Err(Error::Conv);
      } else if session.role() == Role::Server && session.handshake_flight_live {
        session.drop_handshake_flight();
      }
    }
  }
  let validated_hit = session.role() == Role::Server
    && matches!(session.state(), SessionState::Active)
    && header.conv_id == session.conv()
    && header.kind != PacketKind::Hello;
  {
    let path = &mut session.path_li[path_id];
    path.rx_unverified = path.rx_unverified.saturating_add(data.len() as u64);
    if validated_hit {
      path.validated = true;
    }
    match ecn {
      ECN_ECT0 => path.rcv.ect0_cnt = path.rcv.ect0_cnt.saturating_add(1),
      ECN_ECT1 => path.rcv.ect1_cnt = path.rcv.ect1_cnt.saturating_add(1),
      ECN_CE => {
        path.rcv.ce_cnt = path.rcv.ce_cnt.saturating_add(1);
        path.rcv.ack_due = true;
      }
      _ => {}
    }
  }

  match header.kind {
    PacketKind::Data => on_data_pkt(session, path_id, header, data, raw_bytes, &mut reader, now),
    PacketKind::Ack => on_ack_pkt(session, path_id, header, data, &mut reader, now),
    PacketKind::Datagram => {
      on_dgram_pkt(session, path_id, header, data, raw_bytes, &mut reader, now)
    }
    PacketKind::FecParity => on_fec_pkt(session, path_id, header, &mut reader, now),
    _ => on_ctl_pkt(session, path_id, header, &mut reader, now),
  }
}

/// Validates and tallies trailing piggybacked `(Ack | SkipSeq)` frames into a reusable `AckFrame`.
fn validate_trailing(tail: &[u8], ack: &mut AckFrame) -> Result<(usize, bool, bool)> {
  let mut r = Reader::new(tail);
  let mut cnt = 0usize;
  let mut has_skip = false;
  let mut single_ack = false;
  while !r.is_empty() {
    let tag = r.u8()?;
    if tag == PacketKind::Ack.to_u8() {
      ack.decode_into(&mut r)?;
      single_ack = cnt == 0 && r.is_empty();
    } else if tag == TAG_SKIP_SEQ {
      let _ = SkipSeq::decode(&mut r)?;
      has_skip = true;
      single_ack = false;
    } else {
      return Err(Error::Frame);
    }
    cnt += 1;
  }
  Ok((cnt, has_skip, single_ack))
}

fn dispatch_trailing(
  session: &mut MpSession,
  path_id: usize,
  tail: &[u8],
  ack: &mut AckFrame,
  now: Instant,
) -> Result<()> {
  let mut r = Reader::new(tail);
  while !r.is_empty() {
    let tag = r.u8()?;
    if tag == PacketKind::Ack.to_u8() {
      ack.decode_into(&mut r)?;
      on_ack(session, path_id, ack, now);
    } else if tag == TAG_SKIP_SEQ {
      let skip = SkipSeq::decode(&mut r)?;
      on_skip_seq(session, path_id, skip);
    } else {
      return Err(Error::Frame);
    }
  }
  Ok(())
}

fn apply_rx_seq(
  session: &mut MpSession,
  path_id: usize,
  header: &Header,
  is_unreliable_ctl: bool,
  ack_eliciting: bool,
  now: Instant,
) {
  let now_ns = session.rel_ns(now).min(UNSET_NS - 1);
  session.note_recv(now);
  let fresh_seq = {
    let path = &mut session.path_li[path_id];
    if path.state == PathState::Probe {
      path.state = if path.reliable {
        PathState::Standby
      } else {
        PathState::Active
      };
    }
    path.activate_at_ns = UNSET_NS;
    path.activate_try_cnt = 0;
    if is_unreliable_ctl {
      if header.kind != PacketKind::Ack {
        path.rcv.recv_pkt = path.rcv.recv_pkt.saturating_add(1);
      }
      path.rcv.last_recv_ns = now_ns;
      if path.rcv.peer_slot.is_none() {
        path.rcv.peer_slot = Some(header.path_slot);
      }
      true
    } else {
      record_seq(path, header.pkt_seq, header.path_slot, now_ns)
    }
  };
  if ack_eliciting {
    let path = &mut session.path_li[path_id];
    path.rcv.ack_due = true;
    path.rcv.ack_eliciting_cnt = path.rcv.ack_eliciting_cnt.saturating_add(1);
    if path.rcv.ack_from_ns == UNSET_NS {
      path.rcv.ack_from_ns = now_ns;
    }
    if !fresh_seq {
      path.rcv.ack_immediate = true;
    }
  }
}

fn deliver_fec_recovered(
  session: &mut MpSession,
  path_id: usize,
  recovered: &[(u32, Bytes)],
  now: Instant,
) {
  if recovered.is_empty() {
    return;
  }
  let now_ns = session.rel_ns(now).min(UNSET_NS - 1);
  for (rec_seq, rec_bytes) in recovered {
    let mut r = Reader::new(rec_bytes);
    let Ok(tag) = r.u8() else {
      continue;
    };
    if tag != PacketKind::Data.to_u8() {
      continue;
    }
    let Ok(frame) = DataFrame::decode_bytes(&mut r, rec_bytes) else {
      continue;
    };
    let novel = if let Some(path) = session.path_li.get_mut(path_id) {
      let slot = path.rcv.peer_slot.unwrap_or(0);
      let novel = record_seq(path, *rec_seq, slot, now_ns);
      if novel {
        path.rcv.fec_recovered_cnt = path.rcv.fec_recovered_cnt.saturating_add(1);
        path.rcv.ack_due = true;
        path.rcv.ack_eliciting_cnt = path.rcv.ack_eliciting_cnt.saturating_add(1);
        if path.rcv.ack_from_ns == UNSET_NS {
          path.rcv.ack_from_ns = now_ns;
        }
      }
      novel
    } else {
      false
    };
    if novel {
      on_data(session, path_id, frame, now);
    }
  }
}

/// Zero-alloc fast path for `PacketKind::Data` + optional trailing piggybacks.
fn on_data_pkt(
  session: &mut MpSession,
  path_id: usize,
  header: Header,
  data: &[u8],
  raw_bytes: Option<&Bytes>,
  reader: &mut Reader<'_>,
  now: Instant,
) -> Result<usize> {
  if reader.u8()? != PacketKind::Data.to_u8() {
    return Err(Error::Frame);
  }
  let frame = match raw_bytes {
    Some(raw) => DataFrame::decode_bytes(reader, raw)?,
    None => DataFrame::decode(reader)?,
  };
  let tail_off = reader.position();
  let tail = &data[tail_off..];
  if tail.is_empty() {
    apply_rx_seq(session, path_id, &header, false, true, now);
    on_data(session, path_id, frame, now);
    if session.path_li[path_id].fec_dec.is_some() {
      let mut recovered = mem::take(&mut session.sc.fec_recovered);
      recovered.clear();
      if let Some(dec) = session.path_li[path_id].fec_dec.as_mut() {
        dec.on_data_pkt(header.pkt_seq, &data[HEADER_LEN..tail_off], &mut recovered);
      }
      deliver_fec_recovered(session, path_id, &recovered, now);
      recovered.clear();
      session.sc.fec_recovered = recovered;
    }
    return Ok(1);
  }
  let mut ack = mem::take(&mut session.sc.ack1);
  let (tail_cnt, _has_skip, single_ack) = match validate_trailing(tail, &mut ack) {
    Ok(v) => v,
    Err(err) => {
      session.sc.ack1 = ack;
      return Err(err);
    }
  };
  apply_rx_seq(session, path_id, &header, false, true, now);
  on_data(session, path_id, frame, now);
  if single_ack {
    on_ack(session, path_id, &ack, now);
    session.sc.ack1 = ack;
  } else if tail_cnt > 0 {
    let result = dispatch_trailing(session, path_id, tail, &mut ack, now);
    session.sc.ack1 = ack;
    result?;
  } else {
    session.sc.ack1 = ack;
  }
  if session.path_li[path_id].fec_dec.is_some() {
    let mut recovered = mem::take(&mut session.sc.fec_recovered);
    recovered.clear();
    if let Some(dec) = session.path_li[path_id].fec_dec.as_mut() {
      dec.on_data_pkt(header.pkt_seq, &data[HEADER_LEN..tail_off], &mut recovered);
    }
    deliver_fec_recovered(session, path_id, &recovered, now);
    recovered.clear();
    session.sc.fec_recovered = recovered;
  }
  Ok(1 + tail_cnt)
}

/// Zero-alloc fast path for `PacketKind::Ack` + optional trailing `SkipSeq`/`Ack`.
fn on_ack_pkt(
  session: &mut MpSession,
  path_id: usize,
  header: Header,
  data: &[u8],
  reader: &mut Reader<'_>,
  now: Instant,
) -> Result<usize> {
  if reader.u8()? != PacketKind::Ack.to_u8() {
    return Err(Error::Frame);
  }
  let mut ack = mem::take(&mut session.sc.ack1);
  if let Err(err) = ack.decode_into(reader) {
    session.sc.ack1 = ack;
    return Err(err);
  }
  let tail_off = reader.position();
  let tail = &data[tail_off..];
  if tail.is_empty() {
    apply_rx_seq(session, path_id, &header, true, false, now);
    on_ack(session, path_id, &ack, now);
    session.sc.ack1 = ack;
    return Ok(1);
  }
  let mut ack2 = mem::take(&mut session.sc.ack2);
  let (tail_cnt, has_skip_seq, single_ack) = match validate_trailing(tail, &mut ack2) {
    Ok(v) => v,
    Err(err) => {
      session.sc.ack1 = ack;
      session.sc.ack2 = ack2;
      return Err(err);
    }
  };
  apply_rx_seq(session, path_id, &header, !has_skip_seq, has_skip_seq, now);
  on_ack(session, path_id, &ack, now);
  if single_ack {
    on_ack(session, path_id, &ack2, now);
  } else if tail_cnt > 0 {
    let result = dispatch_trailing(session, path_id, tail, &mut ack2, now);
    session.sc.ack2 = ack2;
    session.sc.ack1 = ack;
    result?;
    return Ok(1 + tail_cnt);
  }
  session.sc.ack2 = ack2;
  session.sc.ack1 = ack;
  Ok(1 + tail_cnt)
}

/// Zero-alloc fast path for `PacketKind::Datagram` + optional trailing piggybacks.
fn on_dgram_pkt(
  session: &mut MpSession,
  path_id: usize,
  header: Header,
  data: &[u8],
  raw_bytes: Option<&Bytes>,
  reader: &mut Reader<'_>,
  now: Instant,
) -> Result<usize> {
  if reader.u8()? != PacketKind::Datagram.to_u8() {
    return Err(Error::Frame);
  }
  let payload_len = usize::from(reader.u16_be()?);
  let payload_slice = reader.take(payload_len)?;
  let payload = match raw_bytes {
    Some(raw) => raw.slice_ref(payload_slice),
    None => Bytes::copy_from_slice(payload_slice),
  };
  let tail_off = reader.position();
  let tail = &data[tail_off..];
  if tail.is_empty() {
    apply_rx_seq(session, path_id, &header, false, true, now);
    session.push_ready_dgram(payload);
    return Ok(1);
  }
  let mut ack = mem::take(&mut session.sc.ack1);
  let (tail_cnt, _has_skip, single_ack) = match validate_trailing(tail, &mut ack) {
    Ok(v) => v,
    Err(err) => {
      session.sc.ack1 = ack;
      return Err(err);
    }
  };
  apply_rx_seq(session, path_id, &header, false, true, now);
  session.push_ready_dgram(payload);
  if single_ack {
    on_ack(session, path_id, &ack, now);
  } else if tail_cnt > 0 {
    let result = dispatch_trailing(session, path_id, tail, &mut ack, now);
    session.sc.ack1 = ack;
    result?;
    return Ok(1 + tail_cnt);
  }
  session.sc.ack1 = ack;
  Ok(1 + tail_cnt)
}

/// Receive handler for systematic GF(256) parity packets.
fn on_fec_pkt(
  session: &mut MpSession,
  path_id: usize,
  header: Header,
  reader: &mut Reader<'_>,
  now: Instant,
) -> Result<usize> {
  if reader.u8()? != PacketKind::FecParity.to_u8() {
    return Err(Error::Frame);
  }
  let frame = FecParityFrame::decode(reader)?;
  apply_rx_seq(session, path_id, &header, true, false, now);
  if session.path_li[path_id].reliable {
    return Ok(1);
  }
  let mut recovered = mem::take(&mut session.sc.fec_recovered);
  recovered.clear();
  session.path_li[path_id]
    .ensure_fec_dec()
    .on_parity(&frame, &mut recovered);
  deliver_fec_recovered(session, path_id, &recovered, now);
  recovered.clear();
  session.sc.fec_recovered = recovered;
  Ok(1)
}

/// Fallback path for rare control packets (`Hello`, `HelloAck`, `PathProbe`, `WindowUpdate`, `Ping`, `Close`).
fn on_ctl_pkt(
  session: &mut MpSession,
  path_id: usize,
  header: Header,
  reader: &mut Reader<'_>,
  now: Instant,
) -> Result<usize> {
  let mut frame_li: Vec<Frame> = Vec::with_capacity(2);
  decode_frames(header.kind, reader, &mut frame_li)?;
  let is_unreliable_ctl = matches!(
    header.kind,
    PacketKind::PathProbe | PacketKind::PathProbeAck | PacketKind::ObservedAddr
  );
  let ack_eliciting = !matches!(
    header.kind,
    PacketKind::Hello
      | PacketKind::HelloAck
      | PacketKind::PathProbe
      | PacketKind::PathProbeAck
      | PacketKind::ObservedAddr
      | PacketKind::FecParity
  );
  apply_rx_seq(
    session,
    path_id,
    &header,
    is_unreliable_ctl,
    ack_eliciting,
    now,
  );
  let cnt = frame_li.len();
  for frame in frame_li {
    dispatch(session, path_id, header.pkt_seq, frame, now)?;
  }
  Ok(cnt)
}

fn dispatch(
  session: &mut MpSession,
  path_id: usize,
  pkt_seq: u32,
  frame: Frame,
  now: Instant,
) -> Result<()> {
  match frame {
    Frame::Hello(hello) => {
      if session.role() == Role::Server {
        session.handle_hello(path_id, hello, now)?;
      }
    }
    Frame::HelloAck(hello_ack) => {
      if session.handle_hello_ack(path_id, *hello_ack, pkt_seq, now)? {
        session.drop_handshake_flight();
      }
    }
    Frame::Data(data) => on_data(session, path_id, data, now),
    Frame::Ack(ack) => on_ack(session, path_id, &ack, now),
    Frame::PathProbe(probe) => {
      session.queue_ctl(
        path_id,
        PacketKind::PathProbeAck,
        Frame::PathProbeAck(probe.token),
      );
    }
    Frame::PathProbeAck(token) => on_probe_ack(session, path_id, token, now),
    Frame::WindowUpdate(wnd) => {
      if wnd > 0 {
        session.set_peer_wnd(wnd);
      }
      if let Some(path) = session.path_li.get_mut(path_id) {
        path.rcv.ack_immediate = true;
      }
    }
    Frame::Ping(ts_us) => {
      if (ts_us & PING_ECHO_BIT) == 0 {
        session.queue_ctl(
          path_id,
          PacketKind::Ping,
          Frame::Ping(ts_us | PING_ECHO_BIT),
        );
      } else {
        let now_ns = session.rel_ns(now);
        if let Some(path) = session.path_li.get_mut(path_id) {
          path
            .pmtud
            .note_small_probe_ack(ts_us & !PING_ECHO_BIT, now_ns);
        }
      }
    }
    Frame::SkipSeq(skip) => on_skip_seq(session, path_id, skip),
    Frame::Close(reason) => {
      session.drop_handshake_flight();
      session.set_closed(reason);
      if let Some(path) = session.path_li.get_mut(path_id) {
        path.rcv.ack_immediate = true;
      }
    }
    Frame::ObservedAddr(addr) => {
      session.set_observed_addr(addr);
    }
    Frame::Datagram(payload) => {
      session.push_ready_dgram(payload);
    }
    Frame::FecParity(parity) => {
      if let Some(path) = session.path_li.get_mut(path_id)
        && !path.reliable
      {
        let mut recovered = mem::take(&mut session.sc.fec_recovered);
        recovered.clear();
        path.ensure_fec_dec().on_parity(&parity, &mut recovered);
        deliver_fec_recovered(session, path_id, &recovered, now);
        recovered.clear();
        session.sc.fec_recovered = recovered;
      }
    }
  }
  Ok(())
}

fn on_data(session: &mut MpSession, path_id: usize, data: DataFrame, now: Instant) {
  let len = data.payload.len();
  let is_fin = data.fin();
  if session.is_rx_stream_closed(data.stream_id) {
    if let Some(path) = session.path_li.get_mut(path_id) {
      path.rcv.rx_byte = path.rcv.rx_byte.saturating_add(len as u64);
    }
    return;
  }
  let recv_wnd = session.cfg.recv_wnd_clamped();
  let Some(delivered_bytes) = session.on_rx_data(
    super::stream::RxFrag {
      stream_id: data.stream_id,
      ordered: !data.unordered_ok(),
      msg_seq: data.msg_seq,
      frag_offset: data.frag_offset,
      msg_len: data.msg_len,
      is_fin,
      data: data.payload,
    },
    recv_wnd,
  ) else {
    if let Some(path) = session.path_li.get_mut(path_id) {
      path.rcv.ack_immediate = true;
    }
    return;
  };
  if let Some(path) = session.path_li.get_mut(path_id) {
    path.rcv.rx_byte = path.rcv.rx_byte.saturating_add(len as u64);
  }
  if delivered_bytes > 0 {
    session.push_rate_byte(delivered_bytes, now);
  }
  session.try_reclaim_stream(data.stream_id);
  if is_fin && let Some(path) = session.path_li.get_mut(path_id) {
    path.rcv.ack_immediate = true;
  }
  session.maybe_announce_wnd();
}

fn on_probe_ack(session: &mut MpSession, path_id: usize, token: u64, now: Instant) {
  let now_ns = session.rel_ns(now);
  let Some(path) = session.path_li.get_mut(path_id) else {
    return;
  };
  if token != 0 && path.probe_token == token {
    path.probe_token = 0;
    path.validated = true;
  }
  if let Some(size) = path.pmtud.on_ack(token, now_ns) {
    path.mtu = size;
  }
}

/// Delivery-rate sensor updater paced at `RATE_MIN_DT_NS` so high-rate ACKs
/// never starve sampling or over-decay `PathDelaySensor::bw_bps`.
pub(crate) fn feed_rate(path: &mut LinkPath, now_ns: u64, rs: Option<&mpath_cc::RateSample>) {
  if let Some(sample) = rs
    && sample.valid
    && sample.delivery_rate > 0
  {
    if sample.is_app_limited && sample.delivery_rate < path.sensor.bw_bps() {
      return;
    }
    if path.ack_stamp_ns != UNSET_NS && now_ns.saturating_sub(path.ack_stamp_ns) < RATE_MIN_DT_NS {
      if sample.delivery_rate > path.sensor.bw_bps() {
        path.sensor.on_rate(sample.delivery_rate);
      }
      return;
    }
    path.ack_stamp_byte = path.delivered;
    path.ack_stamp_ns = now_ns.min(UNSET_NS - 1);
    path.sensor.on_rate(sample.delivery_rate);
    return;
  }
  let delivered = path.delivered;
  if path.ack_stamp_ns == UNSET_NS {
    path.ack_stamp_byte = delivered;
    path.ack_stamp_ns = now_ns.min(UNSET_NS - 1);
    return;
  }
  let dt_ns = now_ns.saturating_sub(path.ack_stamp_ns);
  if dt_ns < RATE_MIN_DT_NS {
    return;
  }
  let prev_byte = path.ack_stamp_byte;
  path.ack_stamp_byte = delivered;
  path.ack_stamp_ns = now_ns.min(UNSET_NS - 1);
  let delta = delivered.saturating_sub(prev_byte);
  if delta > 0 {
    let dt_us = (dt_ns / 1_000).max(1);
    let bps = delta.saturating_mul(1_000_000) / dt_us;
    path.sensor.on_rate(bps);
  }
}

#[must_use]
pub(crate) fn early_nack(session: &MpSession, path_id: usize) -> bool {
  session.path_li.get(path_id).is_some_and(|p| {
    p.rcv.ack_due
      && p.rcv.ooo_run >= OOO_NACK_RUN
      && (p.rcv.snack_una != Some(p.rcv.bm.una())
        || p.rcv.bm.hole_epoch() != p.rcv.snack_hole_epoch)
  })
}
