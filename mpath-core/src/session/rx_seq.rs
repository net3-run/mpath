use std::{
  mem,
  time::{Duration, Instant},
};

use super::rx::feed_rate;
use crate::{
  class::StreamClass,
  path::{AckMeta, LinkPath, PathState, REORDER_PKT, SentPacket, UNSET_NS},
  session::{MpSession, RtxJob},
  wire::{AckFrame, NACK_MAX, PacketKind, SLOT_SELF, SackRange, SkipSeq},
};

/// Reinjection queue cap; matches multi-path policer bursts so SACK/NACK loss
/// marking never stalls `peer_wnd`.
pub(crate) const RTX_CAP: usize = 4096;

/// Per-datagram receive bookkeeping: advances the cumulative `una`, tracks
/// the bitmap scoreboard and the out-of-order run that arms early NACKs.
pub(crate) fn record_seq(path: &mut LinkPath, seq: u32, path_slot: u8, now_ns: u64) -> bool {
  let rcv = &mut path.rcv;
  rcv.recv_pkt += 1;
  if rcv.peer_slot.is_none() {
    rcv.peer_slot = Some(path_slot);
  }
  rcv.last_recv_ns = now_ns.min(UNSET_NS - 1);
  if seq == rcv.bm.una() {
    let _ = rcv.bm.record(seq);
    rcv.ooo_run = 0;
    return true;
  }
  let novel = rcv.bm.record(seq);
  if rcv.bm.una() != seq && novel {
    rcv.ooo_run = rcv.ooo_run.saturating_add(1);
  }
  novel
}

pub(crate) fn on_skip_seq(session: &mut MpSession, fallback_path: usize, skip: SkipSeq) {
  let idx = session
    .path_li
    .iter()
    .position(|p| !p.retired && p.rcv.peer_slot == Some(skip.slot))
    .or_else(|| {
      let slot_idx = usize::from(skip.slot);
      session
        .path_li
        .get(slot_idx)
        .filter(|p| !p.retired && p.rcv.peer_slot.is_none())
        .map(|_| slot_idx)
    })
    .or_else(|| {
      session
        .path_li
        .get(fallback_path)
        .filter(|p| !p.retired && p.rcv.peer_slot.is_none())
        .map(|_| fallback_path)
    });
  let Some(path) = idx.and_then(|i| session.path_li.get_mut(i)) else {
    return;
  };
  let _ = path.rcv.bm.record(skip.seq);
}

/// Applies an ack frame (same-path or cross-path SNACK): lane CC + BBRv3 rate
/// sample feed with strict RTT isolation, NACK/bitmap-driven loss marking,
/// and cross-path reinjection using the session scratch buffer.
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
  let now_ns = session.rel_ns(now).min(UNSET_NS - 1);
  if let Some(slot) = session.path_li.get(acked_path_id).map(|p| p.slot) {
    session.confirm_skip(slot, ack.una);
  }
  let max_ack_delay = session.cfg.ack_delay.max(Duration::from_millis(50));
  let ack_delay = Duration::from_micros(u64::from(ack.ack_delay_us)).min(max_ack_delay);
  let range_li: &[SackRange] = &ack.sack_li;
  let rtx_avail = RTX_CAP.saturating_sub(session.rtx_li.len());

  let mut batch = mem::take(&mut session.sc.batch);
  let applied = session.path_li.get_mut(acked_path_id).is_some_and(|path| {
    let hit = path.apply_ack_into(
      ack.una,
      range_li,
      rtx_avail,
      same_path,
      (now, now_ns),
      &mut batch,
    );
    if hit {
      let rs = batch.rate_sample.valid.then_some(&batch.rate_sample);
      feed_rate(path, now_ns, rs);
    }
    hit
  });
  if applied {
    session.credit_wnd(batch.wnd_credit);
    let app_limited_high = session.app_limited(StreamClass::Highspeed);
    let app_limited_smooth = session.app_limited(StreamClass::Smooth);
    let rate_sample = batch.rate_sample.valid.then_some(batch.rate_sample);
    if let Some(path) = session.path_li.get_mut(acked_path_id) {
      for (class, byte, highest, sent_ns) in [
        (
          StreamClass::Highspeed,
          batch.high_byte,
          batch.high_seq,
          batch.high_sent_ns,
        ),
        (
          StreamClass::Smooth,
          batch.smooth_byte,
          batch.smooth_seq,
          batch.smooth_sent_ns,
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
          rate: rate_sample,
          now,
          now_ns,
        };
        // Cross-path SNACKs never feed clean RTT samples onto the origin path.
        // Clamp ack_delay and never subtract it down to zero so peer jitter
        // cannot collapse RTT to 1 us.
        let rtt_sample = if same_path && sent_ns != UNSET_NS {
          let latest_rtt = Duration::from_nanos(now_ns.saturating_sub(sent_ns));
          let adjusted = if latest_rtt > ack_delay {
            latest_rtt - ack_delay
          } else {
            latest_rtt
          };
          Some(adjusted)
        } else {
          None
        };
        match rtt_sample {
          Some(rtt) => path.on_rtt_sample(meta, rtt),
          None => path.credit_ack(meta),
        }
      }
    }
    for skip in batch.retired.drain(..) {
      session.queue_skip(skip, now_ns);
    }
    let mut data_lost = false;
    let acked_slot = session.path_li.get(acked_path_id).map_or(0, |p| p.slot);
    for (seq, sent) in batch.lost.drain(..) {
      if session.handle_lost_packet((acked_path_id, acked_slot), seq, sent, false, now_ns) {
        data_lost = true;
      }
    }
    if data_lost && let Some(path) = session.path_li.get_mut(acked_path_id) {
      path.poll_blackhole(now_ns);
    }
  }
  let acked_cnt = u32::try_from(batch.cnt).unwrap_or(u32::MAX);
  batch.reset();
  session.sc.batch = batch;

  if ack.wnd_bytes > 0 {
    session.set_peer_wnd(ack.wnd_bytes);
  }
  let reliable = session
    .path_li
    .get(acked_path_id)
    .is_some_and(|p| p.reliable);
  if !reliable {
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
        .and_then(|p| p.loss_take_if_eligible(seq, false, now, now_ns))
      else {
        continue;
      };
      if session.handle_lost_packet((acked_path_id, acked_slot), seq, sent, true, now_ns) {
        nack_data_lost = true;
      }
    }
    if nack_data_lost && let Some(path) = session.path_li.get_mut(acked_path_id) {
      path.poll_blackhole(now_ns);
    }
    if let Some(path) = session.path_li.get_mut(acked_path_id)
      && path.state == PathState::Draining
      && path.flight.is_empty()
    {
      path.state = PathState::Closed;
    }
  }
  if let Some(path) = session.path_li.get_mut(acked_path_id) {
    path.apply_ecn_feedback(ack.ce_cnt, now);
    if let Some(enc) = path.fec_enc.as_mut() {
      enc.on_ack_feedback(ack.fec_recovered_cnt, acked_cnt);
    }
  }
}

impl MpSession {
  /// Handles one newly declared lost packet: retires unreliable packets via `SkipSeq`,
  /// otherwise enqueues cross-path/home retransmission and updates path loss/FEC sensors.
  /// Returns `true` when a `Data` packet on `path_id` was marked lost.
  pub(crate) fn handle_lost_packet(
    &mut self,
    origin: (usize, u8),
    seq: u32,
    sent: SentPacket,
    credit_window: bool,
    now_ns: u64,
  ) -> bool {
    let (path_id, slot) = origin;
    if sent.is_unreliable() {
      self.queue_skip(SkipSeq { slot, seq }, now_ns);
      return false;
    }
    let mut data_lost = false;
    if sent.kind == PacketKind::Data {
      if credit_window {
        self.credit_wnd(u64::from(sent.size));
      }
      if let Some(path) = self.path_li.get_mut(path_id) {
        path.record_data_loss(sent.size, sent.sent_ns, now_ns);
        if let Some(enc) = path.fec_enc.as_mut() {
          enc.on_loss_signal();
        }
        data_lost = true;
      }
    }
    self.rtx_li.push_back(RtxJob {
      kind: sent.kind,
      class: sent.class,
      body: sent.body,
      try_cnt: sent.reinject.saturating_add(1),
      home: path_id,
      home_slot: slot,
      orig_seq: seq,
      fresh_seq: false,
      retire_orig: true,
    });
    data_lost
  }
}

/// Builds the receiver ack/SNACK for `path_id` into an existing `AckFrame` scratch slot.
pub(crate) fn build_ack_into(
  session: &MpSession,
  path_id: usize,
  now: Instant,
  ack: &mut AckFrame,
) {
  let now_ns = session.rel_ns(now);
  let path = &session.path_li[path_id];
  let delay_us = if path.rcv.ack_from_ns == UNSET_NS {
    0
  } else {
    u32::try_from(now_ns.saturating_sub(path.rcv.ack_from_ns) / 1_000).unwrap_or(u32::MAX)
  };
  ack.reset(path.rcv.bm.una(), delay_us);
  ack.target_slot = path.rcv.peer_slot.unwrap_or(SLOT_SELF);
  ack.ect0_cnt = path.rcv.ect0_cnt;
  ack.ect1_cnt = path.rcv.ect1_cnt;
  ack.ce_cnt = path.rcv.ce_cnt;
  ack.fec_recovered_cnt = path.rcv.fec_recovered_cnt;
  path.rcv.bm.fill_ack(ack, REORDER_PKT, NACK_MAX);
  ack.wnd_bytes = session.advertised_wnd();
}
