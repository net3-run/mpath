use std::{mem, time::Instant};

use bytes::Bytes;
use mpath_codec::Reader;

use super::{apply_rx_seq, finish_trailing, validate_trailing};
use crate::{
  error::{Error, Result},
  session::MpSession,
  wire::{Header, PacketKind},
};

/// Zero-alloc fast path for `PacketKind::Datagram` + optional trailing piggybacks.
#[expect(
  clippy::too_many_arguments,
  reason = "flat receive hot path avoids per-packet tuple plumbing"
)]
pub(super) fn on_dgram_pkt(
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
  let result = finish_trailing(
    session,
    path_id,
    (tail, tail_cnt, single_ack),
    &mut ack,
    now,
  );
  session.sc.ack1 = ack;
  result?;
  Ok(1 + tail_cnt)
}
