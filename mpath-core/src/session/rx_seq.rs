use std::time::{Duration, Instant};

use super::rx::feed_rate;
use crate::{
  class::StreamClass,
  path::{AckMeta, LinkPath, REORDER_PKT},
  session::{MpSession, RtxJob},
  wire::{AckFrame, PacketKind, SACK_MAX, SLOT_SELF, SackRange, SkipSeq},
};

/// Reinjection queue cap; matches multi-path policer bursts so SACK/NACK loss
/// marking never stalls `peer_wnd`.
pub(crate) const RTX_CAP: usize = 4096;
/// Max explicit NACK entries beyond the 64-bit `gap_bitmap` horizon.
const HOLE_MAX: usize = 8;

/// Per-datagram receive bookkeeping: advances the cumulative `una`, tracks
/// the bitmap scoreboard and the out-of-order run that arms early NACKs.
/// Returns `false` for duplicate sequence numbers (already at or below `una` / covered).
pub(crate) fn record_seq(
  path: &mut LinkPath,
  seq: u32,
  ts_us: u32,
  path_slot: u8,
  now: Instant,
) -> bool {
  let rcv = &mut path.rcv;
  rcv.recv_pkt += 1;
  if rcv.peer_slot.is_none() {
    rcv.peer_slot = Some(path_slot);
  }
  rcv.last_recv = Some(now);
  if seq == rcv.bm.una() {
    let _ = rcv.bm.record(seq);
    rcv.echo_ts = ts_us;
    rcv.ooo_run = 0;
    return true;
  }
  let novel = rcv.bm.record(seq);
  if rcv.bm.una() != seq && novel {
    rcv.echo_ts = ts_us;
    rcv.ooo_run = rcv.ooo_run.saturating_add(1);
  } else if novel {
    rcv.echo_ts = ts_us;
  }
  novel
}

pub(crate) fn on_skip_seq(session: &mut MpSession, fallback_path: usize, skip: SkipSeq) {
  let idx = session
    .path_li
    .iter()
    .position(|p| p.rcv.peer_slot == Some(skip.slot))
    .or_else(|| {
      let slot_idx = usize::from(skip.slot);
      session
        .path_li
        .get(slot_idx)
        .filter(|p| p.rcv.peer_slot.is_none())
        .map(|_| slot_idx)
    })
    .unwrap_or(fallback_path);
  let Some(path) = session.path_li.get_mut(idx) else {
    return;
  };
  let _ = path.rcv.bm.record(skip.seq);
}

/// Applies an ack frame (same-path or cross-path SNACK): lane CC feed with
/// strict RTT isolation, sensor feed, NACK/bitmap-driven loss marking and
/// cross-path reinjection.
pub(crate) fn on_ack(session: &mut MpSession, rx_path_id: usize, ack: &AckFrame, now: Instant) {
  let acked_path_id = if ack.target_slot == SLOT_SELF {
    rx_path_id
  } else {
    let Some(id) = session
      .path_li
      .iter()
      .position(|p| p.slot == ack.target_slot)
    else {
      return;
    };
    id
  };
  let same_path = rx_path_id == acked_path_id;
  let ack_delay = Duration::from_micros(u64::from(ack.ack_delay_us));
  let sack_cnt = usize::from(ack.sack_cnt).min(SACK_MAX);
  let range_li: &[SackRange] = &ack.sack_li[..sack_cnt];
  let rtx_avail = RTX_CAP.saturating_sub(session.rtx_li.len());
  let applied = session.path_li.get_mut(acked_path_id).map(|path| {
    let applied = path.apply_ack(ack.una, range_li, rtx_avail, same_path, now);
    if applied.is_some() {
      feed_rate(path, now);
    }
    applied
  });
  if let Some(Some(mut batch)) = applied {
    session.credit_wnd(batch.wnd_credit);
    let app_limited_high = session.app_limited(StreamClass::Highspeed);
    let app_limited_smooth = session.app_limited(StreamClass::Smooth);
    {
      let Some(path) = session.path_li.get_mut(acked_path_id) else {
        return;
      };
      for (class, byte, highest, clean_at) in [
        (
          StreamClass::Highspeed,
          batch.high_byte,
          batch.high_seq,
          batch.high_at,
        ),
        (
          StreamClass::Smooth,
          batch.smooth_byte,
          batch.smooth_seq,
          batch.smooth_at,
        ),
      ] {
        let Some(highest) = highest else {
          continue;
        };
        let app_limited = if class.lane_high() {
          app_limited_high
        } else {
          app_limited_smooth
        };
        let meta = AckMeta {
          class,
          byte,
          highest,
          ack_delay,
          app_limited,
          now,
        };
        // Cross-path SNACKs never feed clean RTT samples onto the origin path.
        let rtt_sample = if same_path {
          clean_at.map(|at| now.saturating_duration_since(at).saturating_sub(ack_delay))
        } else {
          None
        };
        match rtt_sample {
          Some(rtt) => path.on_rtt_sample(meta, rtt),
          None => path.credit_ack(meta),
        }
      }
    }
    // Cross-path repairs that got acked retire their original seq on the
    // home slot so the receiver's cumulative `una` closes over the hole.
    for skip in batch.retired {
      session.queue_skip(skip, now);
    }
    // Locally proven holes go straight into the reinject queue (unreliable datagrams skip RTX).
    let mut data_lost = false;
    let acked_slot = session.path_li.get(acked_path_id).map_or(0, |p| p.slot);
    for (seq, sent) in batch.lost.drain(..) {
      if sent.is_unreliable() {
        session.queue_skip(
          SkipSeq {
            slot: acked_slot,
            seq,
          },
          now,
        );
        continue;
      }
      if sent.kind == PacketKind::Data
        && let Some(path) = session.path_li.get_mut(acked_path_id)
      {
        path.record_data_loss(sent.size, sent.at, now);
        data_lost = true;
      }
      session.rtx_li.push_back(RtxJob {
        kind: sent.kind,
        class: sent.class,
        body: sent.body,
        try_cnt: sent.reinject.saturating_add(1),
        home: acked_path_id,
        orig_seq: seq,
        fresh_seq: false,
        retire_orig: true,
      });
    }
    if data_lost && let Some(path) = session.path_li.get_mut(acked_path_id) {
      path.poll_blackhole(now);
    }
  }
  if ack.wnd_bytes > 0 {
    session.set_peer_wnd(ack.wnd_bytes);
  }
  let reliable = session
    .path_li
    .get(acked_path_id)
    .is_some_and(|p| p.reliable);
  if !reliable {
    // Explicit 64-bit SNACK gap bitmap + trailing NACK list: fastest loss signal.
    let mut nack_data_lost = false;
    let acked_slot = session.path_li.get(acked_path_id).map_or(0, |p| p.slot);
    for seq in ack
      .iter_gap()
      .chain(ack.nack_li.iter().take(usize::from(ack.nack_cnt)).copied())
    {
      if session.rtx_li.len() >= RTX_CAP {
        break;
      }
      let Some(sent) = session
        .path_li
        .get_mut(acked_path_id)
        .and_then(|p| p.loss_take_if_eligible(seq, false, now))
      else {
        continue;
      };
      if sent.is_unreliable() {
        session.queue_skip(
          SkipSeq {
            slot: acked_slot,
            seq,
          },
          now,
        );
        continue;
      }
      if sent.kind == PacketKind::Data {
        session.credit_wnd(u64::from(sent.size));
        if let Some(path) = session.path_li.get_mut(acked_path_id) {
          path.record_data_loss(sent.size, sent.at, now);
          nack_data_lost = true;
        }
      }
      session.rtx_li.push_back(RtxJob {
        kind: sent.kind,
        class: sent.class,
        body: sent.body,
        try_cnt: sent.reinject.saturating_add(1),
        home: acked_path_id,
        orig_seq: seq,
        fresh_seq: false,
        retire_orig: true,
      });
    }
    if nack_data_lost && let Some(path) = session.path_li.get_mut(acked_path_id) {
      path.poll_blackhole(now);
    }
  }
}

/// Builds the receiver ack/SNACK for `path_id` into an existing `AckFrame` scratch slot.
pub(crate) fn build_ack_into(
  session: &MpSession,
  path_id: usize,
  now: Instant,
  ack: &mut AckFrame,
) {
  let path = &session.path_li[path_id];
  let delay_us = path
    .rcv
    .ack_from
    .map_or(0, |at| now.saturating_duration_since(at).as_micros() as u32);
  ack.reset(path.rcv.bm.una(), path.rcv.echo_ts, delay_us);
  ack.target_slot = path.rcv.peer_slot.unwrap_or(SLOT_SELF);
  path.rcv.bm.fill_ack(ack, REORDER_PKT, HOLE_MAX);
  ack.recv_rate_bps = session.recv_rate_bps();
  ack.wnd_bytes = session.advertised_wnd();
}
