use std::{mem, time::Instant};

use bytes::Bytes;
use mpath_codec::Reader;

use super::{apply_rx_seq, data::on_data};
use crate::{
  error::{Error, Result},
  fec::FecParityFrame,
  path::UNSET_NS,
  session::{MpSession, rx_seq::record_seq},
  wire::{DataFrame, Header, PacketKind},
};

pub(super) fn deliver_fec_recovered(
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
    if on_data(session, path_id, frame, now)
      && let Some(path) = session.path_li.get_mut(path_id)
    {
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
    }
  }
}

/// Receive handler for systematic GF(256) parity packets.
pub(super) fn on_fec_pkt(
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
