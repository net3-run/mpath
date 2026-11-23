use std::time::{Duration, Instant};

use super::{
  tx_data::{collect_pto, flush_data, flush_rtx},
  tx_sched::{ACTIVATE_TRY_MAX, ack_ready_now, activate_backoff, best_ack_path, best_path},
};
use crate::{
  class::StreamClass,
  error::Result,
  path::PathState,
  session::{MpSession, SACK_REFRESH, rx_seq::build_ack},
  wire::{Frame, HEADER_LEN, PacketKind, PathProbe, SkipSeq},
};

/// Probe retry spacing.
pub(crate) const PROBE_RETRY: Duration = Duration::from_secs(1);
/// Probe attempts before settling on the base MTU.
pub(crate) const PROBE_TRY_MAX: u8 = 3;
/// Probe-try sentinel marking a finished or exhausted climb.
pub(crate) const PROBE_DONE: u8 = u8::MAX;
/// Inline path stack capacity before overflowing to heap.
const BUDGET_INLINE_CAP: usize = 32;

/// Per-path, per-lane pacing budget of one transmit call: each lane may
/// send at most `decision.burst_byte_max` bytes before the next wake-up.
pub(crate) struct LaneBudget {
  inline: [[u64; 2]; BUDGET_INLINE_CAP],
  overflow: Vec<[u64; 2]>,
}

impl LaneBudget {
  pub fn new(path_cnt: usize) -> Self {
    let extra = path_cnt.saturating_sub(BUDGET_INLINE_CAP);
    Self {
      inline: [[u64::MAX; 2]; BUDGET_INLINE_CAP],
      overflow: if extra > 0 {
        vec![[u64::MAX; 2]; extra]
      } else {
        Vec::new()
      },
    }
  }

  #[inline]
  fn slot_mut(&mut self, path_id: usize) -> Option<&mut [u64; 2]> {
    if path_id < BUDGET_INLINE_CAP {
      Some(&mut self.inline[path_id])
    } else {
      self.overflow.get_mut(path_id - BUDGET_INLINE_CAP)
    }
  }

  /// Remaining bytes for `(path, class)`; initializes from the decision.
  pub fn avail(
    &mut self,
    session: &MpSession,
    path_id: usize,
    class: StreamClass,
    now: Instant,
  ) -> u64 {
    if class == StreamClass::Control || path_id >= session.path_li.len() {
      return if class == StreamClass::Control {
        u64::MAX
      } else {
        0
      };
    }
    let lane_idx = usize::from(!class.lane_high());
    let Some(entry) = self.slot_mut(path_id) else {
      return 0;
    };
    let left = &mut entry[lane_idx];
    if *left == u64::MAX {
      let burst = session
        .path_li
        .get(path_id)
        .map_or(0, |p| p.lane_of(class).decision(now).burst_byte_max as u64);
      *left = burst;
    }
    *left
  }

  pub fn spend(&mut self, path_id: usize, class: StreamClass, byte: u64) {
    if class == StreamClass::Control {
      return;
    }
    let lane_idx = usize::from(!class.lane_high());
    if let Some(entry) = self.slot_mut(path_id) {
      entry[lane_idx] = entry[lane_idx].saturating_sub(byte);
    }
  }
}

/// Transmit pump output wrapper: counts datagrams and stops on backpressure.
pub(crate) struct TxOut<'a, F: FnMut(usize, &[u8]) -> usize> {
  out: &'a mut F,
  pub cnt: usize,
  blocked: bool,
}

impl<'a, F: FnMut(usize, &[u8]) -> usize> TxOut<'a, F> {
  pub fn new(out: &'a mut F) -> Self {
    Self {
      out,
      cnt: 0,
      blocked: false,
    }
  }

  pub fn emit(&mut self, path_id: usize, buf: &[u8]) -> bool {
    if self.blocked {
      return false;
    }
    if (self.out)(path_id, buf) == 0 {
      self.blocked = true;
      false
    } else {
      self.cnt += 1;
      true
    }
  }

  pub const fn blocked(&self) -> bool {
    self.blocked
  }
}

/// Emits every schedulable datagram through `out`; strict lane priority
/// `Control > Highspeed > Smooth`, cross-path reinjection first.
pub(crate) fn poll_transmit<F: FnMut(usize, &[u8]) -> usize>(
  session: &mut MpSession,
  now: Instant,
  out: &mut F,
) -> usize {
  let mut txo = TxOut::new(out);
  if session.is_closed() {
    flush_close(session, &mut txo, now);
    return txo.cnt;
  }
  session.refill_ctl_all(now);
  if !session.is_active() {
    session.ensure_hello(now, &mut txo);
    session.retransmit_hello(now, &mut txo);
  }
  flush_pending_ctl(session, &mut txo, now);
  flush_pending_skip(session, &mut txo, now);
  flush_ack_li(session, &mut txo, now);
  flush_probe(session, &mut txo, now);
  flush_activate(session, &mut txo, now);
  let mut budget = LaneBudget::new(session.path_li.len());
  flush_keepalive(session, &mut txo, now, &mut budget);
  collect_pto(session, now);
  flush_rtx(session, &mut txo, now, &mut budget);
  flush_data(session, &mut txo, now, &mut budget);
  txo.cnt
}

/// Pops control packets queued by the receive path.
fn flush_pending_ctl<F: FnMut(usize, &[u8]) -> usize>(
  session: &mut MpSession,
  txo: &mut TxOut<F>,
  now: Instant,
) {
  while !txo.blocked() {
    let Some((path_id, kind, frame_li)) = session.pending_ctl.pop_front() else {
      return;
    };
    if !session.send_control_packet(path_id, kind, &frame_li, now, Some(txo)) {
      session.pending_ctl.push_front((path_id, kind, frame_li));
      return;
    }
  }
}

/// Flushes queued `SkipSeq` retirements in reliable batches (up to 64 per datagram)
/// using a stack buffer with zero heap allocation.
fn flush_pending_skip<F: FnMut(usize, &[u8]) -> usize>(
  session: &mut MpSession,
  txo: &mut TxOut<F>,
  now: Instant,
) {
  const SKIP_BATCH_MAX: usize = 64;
  while !txo.blocked() && !session.pending_skip.is_empty() {
    let (path_id, _) = best_ack_path(session, 0, now);
    let ack = build_ack(session, path_id, now);
    let has_holes = ack.gap_bitmap != 0 || ack.nack_cnt > 0;
    let mut batch = [SkipSeq { slot: 0, seq: 0 }; SKIP_BATCH_MAX];
    let mut cnt = 0usize;
    while cnt < SKIP_BATCH_MAX {
      let Some(skip) = session.pending_skip.pop_front() else {
        break;
      };
      batch[cnt] = skip;
      cnt += 1;
    }
    if !session.send_ack_packet(path_id, &ack, &batch[..cnt], now, txo) {
      for &skip in batch[..cnt].iter().rev() {
        session.pending_skip.push_front(skip);
      }
      return;
    }
    session.note_ack_sent(path_id, has_holes, now);
  }
}

/// One `Close` per active path, then the session stays quiet.
fn flush_close<F: FnMut(usize, &[u8]) -> usize>(
  session: &mut MpSession,
  txo: &mut TxOut<F>,
  now: Instant,
) {
  if !session.close_pending() {
    return;
  }
  let reason = session.close_reason();
  for path_id in 0..session.path_li.len() {
    if txo.blocked() {
      return;
    }
    let frame_li = [Frame::Close(reason)];
    if !session.send_control_packet(path_id, PacketKind::Close, &frame_li, now, Some(txo)) {
      return;
    }
  }
  session.finish_close_flush();
}

/// Decimated ACKs + low-latency cross-path SNACKs when gaps are detected.
fn flush_ack_li<F: FnMut(usize, &[u8]) -> usize>(
  session: &mut MpSession,
  txo: &mut TxOut<F>,
  now: Instant,
) {
  for path_id in 0..session.path_li.len() {
    if txo.blocked() {
      return;
    }
    let Some(p) = session.path_li.get(path_id) else {
      continue;
    };
    let delay_due = p.rcv.ack_due
      && p
        .rcv
        .ack_from
        .is_some_and(|at| now.saturating_duration_since(at) >= session.cfg.ack_delay);
    let hole_refresh = p.rcv.bm.has_ooo()
      && p.rcv.last_ack_at.is_none_or(|at| {
        now.saturating_duration_since(at) >= session.cfg.ack_delay.max(SACK_REFRESH)
      });
    if !ack_ready_now(session, path_id) && !delay_due && !hole_refresh {
      continue;
    }
    let ack = build_ack(session, path_id, now);
    let has_holes = ack.gap_bitmap != 0 || ack.nack_cnt > 0;
    let multi_hole = ack.gap_bitmap.count_ones() >= 2 || ack.nack_cnt >= 2;
    let high_loss = p.lane[0].snapshot().loss_ppm > 50_000;
    let fresh_snack =
      p.rcv.snack_una != Some(ack.una) || p.rcv.bm.hole_epoch() != p.rcv.snack_hole_epoch;
    if has_holes {
      let (primary, secondary) = best_ack_path(session, path_id, now);
      let send_sec = fresh_snack && secondary.is_some() && (multi_hole || high_loss);
      if !session.send_ack_packet(primary, &ack, &[], now, txo) {
        return;
      }
      session.note_ack_sent(path_id, has_holes, now);
      if send_sec
        && let Some(sec) = secondary
        && !txo.blocked()
      {
        let _ = session.send_ack_packet(sec, &ack, &[], now, txo);
      }
    } else {
      if !session.send_ack_packet(path_id, &ack, &[], now, txo) {
        return;
      }
      session.note_ack_sent(path_id, has_holes, now);
    }
  }
}

/// Reactivates `Probe` paths with lightweight token-0 probes so initial
/// handshake packet loss never permanently disables a secondary UDP socket.
fn flush_activate<F: FnMut(usize, &[u8]) -> usize>(
  session: &mut MpSession,
  txo: &mut TxOut<F>,
  now: Instant,
) {
  if !session.is_active() {
    return;
  }
  for path_id in 0..session.path_li.len() {
    if txo.blocked() {
      return;
    }
    let due = session.path_li.get(path_id).is_some_and(|p| {
      p.state == PathState::Probe
        && p.activate_try_cnt < ACTIVATE_TRY_MAX
        && p
          .activate_at
          .is_none_or(|at| now >= at + activate_backoff(p.activate_try_cnt))
    });
    if !due {
      continue;
    }
    let frame_li = [Frame::PathProbe(PathProbe {
      token: 0,
      pad_len: 0,
    })];
    if !session.send_control_packet(path_id, PacketKind::PathProbe, &frame_li, now, Some(txo)) {
      return;
    }
    if let Some(path) = session.path_li.get_mut(path_id) {
      path.activate_at = Some(now);
      path.activate_try_cnt = path.activate_try_cnt.saturating_add(1);
    }
  }
}

/// MTU probes on active paths, budget-bounded.
fn flush_probe<F: FnMut(usize, &[u8]) -> usize>(
  session: &mut MpSession,
  txo: &mut TxOut<F>,
  now: Instant,
) {
  if !session.is_active() || session.cfg.mtu_max <= session.cfg.mtu_base {
    return;
  }
  for path_id in 0..session.path_li.len() {
    if txo.blocked() {
      return;
    }
    let expired = session.path_li.get(path_id).is_some_and(|p| {
      p.probe_try_cnt >= PROBE_TRY_MAX
        && p.probe_try_cnt != PROBE_DONE
        && p.probe_at.is_some_and(|at| now >= at + PROBE_RETRY)
    });
    if expired {
      let path = &mut session.path_li[path_id];
      path.probe_at = None;
      path.probe_try_cnt = PROBE_DONE;
      continue;
    }
    let start = {
      let Some(path) = session.path_li.get(path_id) else {
        continue;
      };
      path.state == PathState::Active
        && path.probe_try_cnt < PROBE_TRY_MAX
        && path.probe_at.is_none_or(|at| now >= at + PROBE_RETRY)
    };
    if !start {
      continue;
    }
    let token = match fresh_token() {
      Ok(token) => token,
      Err(_) => continue,
    };
    // tag + token + pad_len = 11 bytes on top of the fixed header.
    let head = HEADER_LEN + 11;
    let pad = usize::from(session.cfg.mtu_max.min(session.peer_mtu())).saturating_sub(head);
    let frame_li = [Frame::PathProbe(PathProbe {
      token,
      pad_len: pad.min(u16::MAX as usize) as u16,
    })];
    if !session.send_control_packet(path_id, PacketKind::PathProbe, &frame_li, now, Some(txo)) {
      return;
    }
    if let Some(path) = session.path_li.get_mut(path_id) {
      path.probe_token = token;
      path.probe_at = Some(now);
      path.probe_try_cnt += 1;
    }
  }
}

/// Keepalive ping after a silent period.
fn flush_keepalive<F: FnMut(usize, &[u8]) -> usize>(
  session: &mut MpSession,
  txo: &mut TxOut<F>,
  now: Instant,
  budget: &mut LaneBudget,
) {
  if !session.is_active() {
    return;
  }
  let idle = now.saturating_duration_since(session.last_xmit.max(session.last_ping));
  if idle < session.cfg.keepalive {
    return;
  }
  let Some(path_id) = best_path(session, StreamClass::Control, HEADER_LEN + 8, now, budget) else {
    return;
  };
  let ts = session.ts_us(now);
  let frame_li = [Frame::Ping(ts)];
  if session.send_control_packet(path_id, PacketKind::Ping, &frame_li, now, Some(txo)) {
    session.note_ping(now);
  }
}

/// Random non-zero 64-bit probe token (`0` is reserved for reactivation probes).
fn fresh_token() -> Result<u64> {
  Ok(getrandom::u64()? | 1)
}
