use std::{mem, time::Instant};

use bytes::Bytes;
use mpath_codec::Reader;

use super::{apply_rx_seq, fec::deliver_fec_recovered, finish_trailing, validate_trailing};
use crate::{
  error::{Error, Result},
  session::{MpSession, stream::RxFrag},
  wire::{DataFrame, HEADER_LEN, Header, PacketKind},
};

/// Zero-alloc fast path for `PacketKind::Data` + optional trailing piggybacks.
#[expect(
  clippy::too_many_arguments,
  reason = "flat receive hot path avoids per-packet tuple plumbing"
)]
pub(super) fn on_data_pkt(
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
    let accepted = on_data(session, path_id, frame, now);
    apply_rx_seq(session, path_id, &header, !accepted, true, now);
    if accepted {
      feed_fec_data(
        session,
        path_id,
        header.pkt_seq,
        &data[HEADER_LEN..tail_off],
        now,
      );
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
  let accepted = on_data(session, path_id, frame, now);
  apply_rx_seq(session, path_id, &header, !accepted, true, now);
  let result = finish_trailing(
    session,
    path_id,
    (tail, tail_cnt, single_ack),
    &mut ack,
    now,
  );
  session.sc.ack1 = ack;
  result?;
  if accepted {
    feed_fec_data(
      session,
      path_id,
      header.pkt_seq,
      &data[HEADER_LEN..tail_off],
      now,
    );
  }
  Ok(1 + tail_cnt)
}

fn feed_fec_data(
  session: &mut MpSession,
  path_id: usize,
  pkt_seq: u32,
  frame_bytes: &[u8],
  now: Instant,
) {
  if session.path_li[path_id].fec_dec.is_none() {
    return;
  }
  let mut recovered = mem::take(&mut session.sc.fec_recovered);
  recovered.clear();
  if let Some(dec) = session.path_li[path_id].fec_dec.as_mut() {
    dec.on_data_pkt(pkt_seq, frame_bytes, &mut recovered);
  }
  deliver_fec_recovered(session, path_id, &recovered, now);
  recovered.clear();
  session.sc.fec_recovered = recovered;
}

pub(super) fn on_data(
  session: &mut MpSession,
  path_id: usize,
  data: DataFrame,
  now: Instant,
) -> bool {
  let len = data.payload.len();
  let is_fin = data.fin();
  if session.is_rx_stream_closed(data.stream_id) {
    if let Some(path) = session.path_li.get_mut(path_id) {
      path.rcv.rx_byte = path.rcv.rx_byte.saturating_add(len as u64);
    }
    return true;
  }
  let recv_wnd = session.cfg.recv_wnd_clamped();
  let Some(delivered_byte) = session.on_rx_data(
    RxFrag {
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
      path.rcv.ack_due = true;
      path.rcv.ack_immediate = true;
    }
    return false;
  };
  if let Some(path) = session.path_li.get_mut(path_id) {
    path.rcv.rx_byte = path.rcv.rx_byte.saturating_add(len as u64);
  }
  if delivered_byte > 0 {
    session.push_rate_byte(delivered_byte, now);
  }
  session.try_reclaim_stream(data.stream_id);
  if is_fin && let Some(path) = session.path_li.get_mut(path_id) {
    path.rcv.ack_immediate = true;
  }
  session.maybe_announce_wnd();
  true
}
