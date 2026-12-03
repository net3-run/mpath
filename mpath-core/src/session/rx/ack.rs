use std::{mem, time::Instant};

use mpath_codec::Reader;

use super::{apply_rx_seq, finish_trailing, validate_trailing};
use crate::{
  error::{Error, Result},
  session::{MpSession, rx_seq::on_ack},
  wire::{Header, PacketKind},
};

/// Zero-alloc fast path for `PacketKind::Ack` + optional trailing `SkipSeq`/`Ack`.
pub(super) fn on_ack_pkt(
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
  let result = finish_trailing(
    session,
    path_id,
    (tail, tail_cnt, single_ack),
    &mut ack2,
    now,
  );
  session.sc.ack2 = ack2;
  session.sc.ack1 = ack;
  result?;
  Ok(1 + tail_cnt)
}
