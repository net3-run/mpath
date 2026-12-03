use std::{mem, time::Instant};

use mpath_codec::Writer;

use crate::{
  session::{MpSession, rx_seq::build_ack_into},
  wire::{AckFrame, PacketKind},
};

/// Bytes reserved for a piggybacked ACK inside a data or datagram packet.
pub(super) const ACK_RESERVE: usize = 48;

/// Appends a piggybacked ACK when one is due, rewinding the writer if it does
/// not fit in the budget left by the data frame.
///
/// Returns whether the ACK was written; callers must only report it as sent in
/// that case so the receive path keeps retrying.
#[inline]
pub(super) fn write_piggyback_ack(w: &mut Writer<'_>, ack: Option<&AckFrame>) -> bool {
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
pub(super) fn take_built_ack(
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
