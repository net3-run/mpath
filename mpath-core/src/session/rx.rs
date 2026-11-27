use std::time::{Duration, Instant};

use bytes::Bytes;
use mpath_codec::Reader;

use super::rx_seq::{on_ack, on_skip_seq, record_seq};
use crate::{
  error::{Error, Result},
  path::{LinkPath, PathState},
  session::{MpSession, Role, SessionState},
  wire::{
    AckFrame, DataFrame, Frame, HEADER_LEN, Header, PING_ECHO_BIT, PacketKind, SkipSeq,
    decode_frames,
  },
};

/// Minimum ack-interval for delivery-rate sampling.
pub(crate) const RATE_MIN_DT: Duration = Duration::from_millis(10);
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
  }

  match header.kind {
    PacketKind::Data => on_data_pkt(session, path_id, header, data, raw_bytes, &mut reader, now),
    PacketKind::Ack => on_ack_pkt(session, path_id, header, data, &mut reader, now),
    PacketKind::Datagram => {
      on_dgram_pkt(session, path_id, header, data, raw_bytes, &mut reader, now)
    }
    _ => on_ctl_pkt(session, path_id, header, &mut reader, now),
  }
}

/// Validates and tallies trailing piggybacked `(Ack | SkipSeq)` frames into a reusable `AckFrame`.
/// Returns `(cnt, has_skip, single_ack)`. When `single_ack` is true, `ack` already holds the decoded frame.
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
    path.activate_at = None;
    path.activate_try_cnt = 0;
    if is_unreliable_ctl {
      if header.kind != PacketKind::Ack {
        path.rcv.recv_pkt = path.rcv.recv_pkt.saturating_add(1);
      }
      path.rcv.last_recv = Some(now);
      if path.rcv.peer_slot.is_none() {
        path.rcv.peer_slot = Some(header.path_slot);
      }
      true
    } else {
      record_seq(path, header.pkt_seq, header.ts_us, header.path_slot, now)
    }
  };
  if ack_eliciting {
    let path = &mut session.path_li[path_id];
    path.rcv.ack_due = true;
    path.rcv.ack_eliciting_cnt = path.rcv.ack_eliciting_cnt.saturating_add(1);
    if path.rcv.ack_from.is_none() {
      path.rcv.ack_from = Some(now);
    }
    if !fresh_seq {
      path.rcv.ack_immediate = true;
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
    return Ok(1);
  }
  let mut ack = AckFrame::new(0, 0, 0);
  let (tail_cnt, _has_skip, single_ack) = validate_trailing(tail, &mut ack)?;
  apply_rx_seq(session, path_id, &header, false, true, now);
  on_data(session, path_id, frame, now);
  if single_ack {
    on_ack(session, path_id, &ack, now);
  } else if tail_cnt > 0 {
    dispatch_trailing(session, path_id, tail, &mut ack, now)?;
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
  let mut ack = AckFrame::new(0, 0, 0);
  ack.decode_into(reader)?;
  let tail_off = reader.position();
  let tail = &data[tail_off..];
  if tail.is_empty() {
    apply_rx_seq(session, path_id, &header, true, false, now);
    on_ack(session, path_id, &ack, now);
    return Ok(1);
  }
  let mut ack2 = AckFrame::new(0, 0, 0);
  let (tail_cnt, has_skip_seq, single_ack) = validate_trailing(tail, &mut ack2)?;
  apply_rx_seq(session, path_id, &header, !has_skip_seq, has_skip_seq, now);
  on_ack(session, path_id, &ack, now);
  if single_ack {
    on_ack(session, path_id, &ack2, now);
  } else if tail_cnt > 0 {
    dispatch_trailing(session, path_id, tail, &mut ack2, now)?;
  }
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
  let mut ack = AckFrame::new(0, 0, 0);
  let (tail_cnt, _has_skip, single_ack) = validate_trailing(tail, &mut ack)?;
  apply_rx_seq(session, path_id, &header, false, true, now);
  session.push_ready_dgram(payload);
  if single_ack {
    on_ack(session, path_id, &ack, now);
  } else if tail_cnt > 0 {
    dispatch_trailing(session, path_id, tail, &mut ack, now)?;
  }
  Ok(1 + tail_cnt)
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
    dispatch(session, path_id, frame, now)?;
  }
  Ok(cnt)
}

fn dispatch(session: &mut MpSession, path_id: usize, frame: Frame, now: Instant) -> Result<()> {
  match frame {
    Frame::Hello(hello) => {
      if session.role() == Role::Server {
        session.handle_hello(path_id, hello, now)?;
      }
    }
    Frame::HelloAck(hello_ack) => {
      if session.handle_hello_ack(path_id, hello_ack, now)? {
        session.drop_handshake_flight();
      }
    }
    Frame::Data(data) => on_data(session, path_id, data, now),
    Frame::Ack(ack) => on_ack(session, path_id, &ack, now),
    Frame::PathProbe(probe) => {
      // Answer immediately; the probe doubles as the peer's MTU probe.
      let frame_li = vec![Frame::PathProbeAck(probe.token)];
      session.queue_ctl(path_id, PacketKind::PathProbeAck, frame_li);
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
        let frame_li = vec![Frame::Ping(ts_us | PING_ECHO_BIT)];
        session.queue_ctl(path_id, PacketKind::Ping, frame_li);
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
  }
  Ok(())
}

/// Inserts a data fragment into its stream and flags immediate ack on FIN or window pressure.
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
    // Beyond the advertised window: drop the bytes but flush ACKs promptly.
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
  // Announce credit growth so a drained peer never stalls.
  session.maybe_announce_wnd();
}

/// Confirms one PMTUD probe. Token `0` is a lightweight reactivation probe the
/// generic path activation already handled, so it confirms no size.
fn on_probe_ack(session: &mut MpSession, path_id: usize, token: u64, now: Instant) {
  let Some(path) = session.path_li.get_mut(path_id) else {
    return;
  };
  if token != 0 && path.probe_token == token {
    path.probe_token = 0;
    path.validated = true;
  }
  if let Some(size) = path.pmtud.on_ack(token, now) {
    path.mtu = size;
  }
}

/// Feeds the ack-interval delivery rate into the path sensor without advancing
/// `ack_stamp` while `dt < RATE_MIN_DT`, so high-rate ACKs never starve sampling.
pub(crate) fn feed_rate(path: &mut LinkPath, now: Instant) {
  let delivered = path.delivered;
  let Some((prev_byte, prev_at)) = path.ack_stamp else {
    path.ack_stamp = Some((delivered, now));
    return;
  };
  let dt = now.saturating_duration_since(prev_at);
  if dt < RATE_MIN_DT {
    return;
  }
  path.ack_stamp = Some((delivered, now));
  let delta = delivered.saturating_sub(prev_byte);
  if delta > 0 {
    let bps = delta.saturating_mul(1_000_000) / dt.as_micros().max(1) as u64;
    path.sensor.on_rate(bps);
  }
}

/// Early-NACK trigger: `ooo_run` crossed the out-of-order mark while holes changed.
#[must_use]
pub(crate) fn early_nack(session: &MpSession, path_id: usize) -> bool {
  session.path_li.get(path_id).is_some_and(|p| {
    p.rcv.ack_due
      && p.rcv.ooo_run >= OOO_NACK_RUN
      && (p.rcv.snack_una != Some(p.rcv.bm.una())
        || p.rcv.bm.hole_epoch() != p.rcv.snack_hole_epoch)
  })
}
