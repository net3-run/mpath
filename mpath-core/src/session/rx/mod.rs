mod ack;
mod ctl;
mod data;
mod dgram;
mod fec;

use std::time::Instant;

use bytes::Bytes;
use mpath_codec::Reader;
use mpath_link::{ECN_CE, ECN_ECT0, ECN_ECT1};

use super::rx_seq::{on_ack, on_skip_seq, record_seq};
use crate::{
  error::{Error, Result},
  path::{LinkPath, PathState, UNSET_NS},
  session::{MpSession, Role, SessionState},
  wire::{AckFrame, HEADER_LEN, Header, PacketKind, SkipSeq, TAG_SKIP_SEQ},
};

/// Minimum ack-interval for delivery-rate sampling.
pub(crate) const RATE_MIN_DT_NS: u64 = 10_000_000;
/// NACK early trigger: holes are pushed after this many out-of-order pkts.
pub(crate) const OOO_NACK_RUN: u8 = 2;
/// Receive entry point of the sans-I/O core (`raw_bytes` enables zero-copy `DataFrame` slicing).
pub(crate) fn on_datagram(
  session: &mut MpSession,
  path_id: usize,
  data: &[u8],
  raw_bytes: Option<&Bytes>,
  ecn: u8,
  now: Instant,
) -> Result<usize> {
  if path_id >= session.path_li.len() || session.path_li[path_id].retired || data.len() < HEADER_LEN
  {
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
    PacketKind::Data => {
      data::on_data_pkt(session, path_id, header, data, raw_bytes, &mut reader, now)
    }
    PacketKind::Ack => ack::on_ack_pkt(session, path_id, header, data, &mut reader, now),
    PacketKind::Datagram => {
      dgram::on_dgram_pkt(session, path_id, header, data, raw_bytes, &mut reader, now)
    }
    PacketKind::FecParity => fec::on_fec_pkt(session, path_id, header, &mut reader, now),
    _ => ctl::on_ctl_pkt(session, path_id, header, &mut reader, now),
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

pub(super) fn finish_trailing(
  session: &mut MpSession,
  path_id: usize,
  tail_info: (&[u8], usize, bool),
  ack: &mut AckFrame,
  now: Instant,
) -> Result<()> {
  let (tail, tail_cnt, single_ack) = tail_info;
  if single_ack {
    on_ack(session, path_id, ack, now);
    Ok(())
  } else if tail_cnt > 0 {
    dispatch_trailing(session, path_id, tail, ack, now)
  } else {
    Ok(())
  }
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
