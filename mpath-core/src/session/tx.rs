use std::{
  mem, slice,
  time::{Duration, Instant},
};

use super::{
  tx_data::{collect_deadline_reinject, collect_pto, flush_data, flush_dgram, flush_rtx},
  tx_sched::{
    ACTIVATE_TRY_MAX, PathPick, ack_ready_now, activate_backoff_ns, anti_amp_ok, best_ack_path,
    best_path,
  },
};
use crate::{
  class::StreamClass,
  error::Result,
  path::{PathState, UNSET_NS},
  session::{MpSession, SACK_REFRESH, rx_seq::build_ack_into},
  wire::{CloseReason, Frame, HEADER_LEN, PING_ECHO_BIT, PacketKind, PathProbe, SkipSeq},
};

const BUDGET_INLINE_CAP: usize = 32;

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

/// Direct-encode packet sink allowing caller-owned pooled buffers without an intermediate copy.
pub trait TxSink {
  fn acquire(&mut self, path_id: usize, cap: usize) -> Option<&mut [u8]>;
  fn commit(&mut self, path_id: usize, len: usize) -> bool;
  fn abort(&mut self, _path_id: usize) {}
}

pub(crate) struct TxOut<'a, S: TxSink> {
  pub(crate) sink: &'a mut S,
  pub cnt: usize,
  blocked: bool,
}

impl<'a, S: TxSink> TxOut<'a, S> {
  pub fn new(sink: &'a mut S) -> Self {
    Self {
      sink,
      cnt: 0,
      blocked: false,
    }
  }

  #[inline]
  pub const fn blocked(&self) -> bool {
    self.blocked
  }

  #[inline]
  pub fn mark_blocked(&mut self) {
    self.blocked = true;
  }
}

pub(crate) fn poll_transmit<S: TxSink>(
  session: &mut MpSession,
  now: Instant,
  sink: &mut S,
) -> usize {
  let now_ns = session.rel_ns(now).min(UNSET_NS - 1);
  let mut txo = TxOut::new(sink);
  if session.is_closed() {
    flush_close(session, &mut txo, now);
    return txo.cnt;
  }
  if session.is_active()
    && !session.cfg.idle_timeout.is_zero()
    && now.saturating_duration_since(session.last_recv_at()) >= session.cfg.idle_timeout
  {
    session.close(CloseReason::Timeout, now);
    flush_close(session, &mut txo, now);
    return txo.cnt;
  }
  session.refill_ctl_all(now_ns);
  if !session.is_active() {
    session.ensure_hello(now, &mut txo);
    session.retransmit_hello(now, &mut txo);
    if session.is_closed() {
      flush_close(session, &mut txo, now);
      return txo.cnt;
    }
  }
  flush_pending_ctl(session, &mut txo, now);
  session.retry_skip(now_ns);
  flush_pending_skip(session, &mut txo, now, now_ns);
  flush_ack_li(session, &mut txo, now, now_ns);
  flush_probe(session, &mut txo, now, now_ns);
  flush_pmtud_confirm(session, &mut txo, now, now_ns);
  flush_activate(session, &mut txo, now, now_ns);
  let mut budget = LaneBudget::new(session.path_li.len());
  flush_keepalive(session, &mut txo, now, now_ns, &mut budget);
  flush_lane_keepalive(session, &mut txo, now, now_ns);
  collect_pto(session, now, now_ns);
  collect_deadline_reinject(session, now, now_ns);
  flush_rtx(session, &mut txo, now, now_ns, &mut budget);
  flush_dgram(session, &mut txo, now, now_ns, &mut budget);
  flush_data(session, &mut txo, now, now_ns, &mut budget);
  if !session.pending_skip.is_empty() {
    flush_pending_skip(session, &mut txo, now, now_ns);
  }
  txo.cnt
}

fn flush_pending_ctl<S: TxSink>(session: &mut MpSession, txo: &mut TxOut<S>, now: Instant) {
  while !txo.blocked() {
    let Some((path_id, kind, frame)) = session.pending_ctl.pop_front() else {
      return;
    };
    if session.path_li.get(path_id).is_none_or(|p| p.retired) {
      continue;
    }
    if !session.send_control_packet(path_id, kind, slice::from_ref(&frame), now, txo) {
      session.pending_ctl.push_front((path_id, kind, frame));
      return;
    }
  }
}

fn flush_pending_skip<S: TxSink>(
  session: &mut MpSession,
  txo: &mut TxOut<S>,
  now: Instant,
  now_ns: u64,
) {
  const SKIP_BATCH_MAX: usize = 64;
  if session.pending_skip.is_empty() || session.path_li.is_empty() || txo.blocked() {
    return;
  }
  let mut ack = mem::take(&mut session.sc.ack1);
  while !txo.blocked() && !session.pending_skip.is_empty() {
    let (path_id, _) = best_ack_path(session, 0, now);
    build_ack_into(session, path_id, now, &mut ack);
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
    if !session.send_ack_packet(path_id, &mut ack, &batch[..cnt], now, txo) {
      for &skip in batch[..cnt].iter().rev() {
        session.pending_skip.push_front(skip);
      }
      session.sc.ack1 = ack;
      return;
    }
    session.note_ack_sent(path_id, has_holes, now_ns);
  }
  session.sc.ack1 = ack;
}

fn flush_close<S: TxSink>(session: &mut MpSession, txo: &mut TxOut<S>, now: Instant) {
  if !session.close_pending() {
    return;
  }
  let reason = session.close_reason();
  for path_id in 0..session.path_li.len() {
    if txo.blocked() {
      break;
    }
    if session.path_li[path_id].retired {
      continue;
    }
    let frame_li = [Frame::Close(reason)];
    if !session.send_control_packet(path_id, PacketKind::Close, &frame_li, now, txo) {
      break;
    }
  }
  // Close is best-effort: never let a blocked or dead carrier keep
  // `close_pending` true forever (that makes `next_timer` and driver teardown spin).
  session.finish_close_flush();
}

fn flush_ack_li<S: TxSink>(session: &mut MpSession, txo: &mut TxOut<S>, now: Instant, now_ns: u64) {
  let ack_delay_ns = u64::try_from(session.cfg.ack_delay.as_nanos()).unwrap_or(u64::MAX);
  let refresh_ns =
    u64::try_from(session.cfg.ack_delay.max(SACK_REFRESH).as_nanos()).unwrap_or(u64::MAX);
  let mut ack = mem::take(&mut session.sc.ack1);
  for path_id in 0..session.path_li.len() {
    if txo.blocked() {
      break;
    }
    let Some(p) = session.path_li.get(path_id) else {
      continue;
    };
    let delay_due = p.rcv.ack_due
      && p.rcv.ack_from_ns != UNSET_NS
      && now_ns.saturating_sub(p.rcv.ack_from_ns) >= ack_delay_ns;
    let hole_refresh = p.rcv.bm.has_ooo()
      && (p.rcv.last_ack_at_ns == UNSET_NS
        || now_ns.saturating_sub(p.rcv.last_ack_at_ns) >= refresh_ns);
    if !ack_ready_now(session, path_id) && !delay_due && !hole_refresh {
      continue;
    }
    build_ack_into(session, path_id, now, &mut ack);
    let has_holes = ack.gap_bitmap != 0 || ack.nack_cnt > 0;
    let multi_hole = ack.gap_bitmap.count_ones() >= 2 || ack.nack_cnt >= 2;
    let loss_ppm = p.lane[0].loss_ppm();
    let high_loss = loss_ppm > 50_000;
    let severe_loss = loss_ppm > 150_000;
    let fresh_snack =
      p.rcv.snack_una != Some(ack.una) || p.rcv.bm.hole_epoch() != p.rcv.snack_hole_epoch;
    if has_holes {
      let (primary, secondary) = best_ack_path(session, path_id, now);
      let send_sec = fresh_snack && secondary.is_some() && (multi_hole || high_loss);
      if !session.send_ack_packet(primary, &mut ack, &[], now, txo) {
        if txo.blocked() {
          break;
        }
        continue;
      }
      session.note_ack_sent(path_id, has_holes, now_ns);
      if send_sec
        && let Some(sec) = secondary
        && !txo.blocked()
      {
        let _ = session.send_ack_packet(sec, &mut ack, &[], now, txo);
      }
    } else {
      let src_srtt = p.sensor.srtt();
      let maybe_cross = session.path_li.len() > 1
        && (p.state != PathState::Active
          || (!src_srtt.is_zero()
            && (severe_loss || src_srtt >= Duration::from_millis(20))
            && !p.rcv.clean_ack_cnt.is_multiple_of(4)));
      let send_id = if maybe_cross {
        let (best_id, _) = best_ack_path(session, path_id, now);
        let best_srtt = session.path_li[best_id].sensor.srtt();
        let slow_reverse = !best_srtt.is_zero() && src_srtt > best_srtt.saturating_mul(2);
        if best_id != path_id
          && (p.state != PathState::Active
            || (!best_srtt.is_zero() && (severe_loss || slow_reverse)))
        {
          best_id
        } else {
          path_id
        }
      } else {
        path_id
      };
      if !session.send_ack_packet(send_id, &mut ack, &[], now, txo) {
        if txo.blocked() {
          break;
        }
        continue;
      }
      if let Some(sp) = session.path_li.get_mut(path_id) {
        sp.rcv.clean_ack_cnt = sp.rcv.clean_ack_cnt.wrapping_add(1);
      }
      session.note_ack_sent(path_id, has_holes, now_ns);
    }
  }
  session.sc.ack1 = ack;
}

fn flush_activate<S: TxSink>(
  session: &mut MpSession,
  txo: &mut TxOut<S>,
  now: Instant,
  now_ns: u64,
) {
  if !session.is_active() {
    return;
  }
  for path_id in 0..session.path_li.len() {
    if txo.blocked() {
      return;
    }
    let (due, exhausted) = session.path_li.get(path_id).map_or((false, false), |p| {
      if p.state != PathState::Probe {
        return (false, false);
      }
      let elapsed = p.activate_at_ns == UNSET_NS
        || now_ns
          >= p
            .activate_at_ns
            .saturating_add(activate_backoff_ns(p.activate_try_cnt));
      if p.activate_try_cnt < ACTIVATE_TRY_MAX {
        (elapsed, false)
      } else {
        (false, elapsed)
      }
    });
    if exhausted && session.has_other_live_path(path_id) {
      session.on_path_lost(path_id, now);
      continue;
    }
    if !due {
      continue;
    }
    let frame_li = [Frame::PathProbe(PathProbe {
      token: 0,
      pad_len: 0,
    })];
    if !session.send_control_packet(path_id, PacketKind::PathProbe, &frame_li, now, txo) {
      if txo.blocked() {
        return;
      }
      continue;
    }
    if let Some(path) = session.path_li.get_mut(path_id) {
      path.activate_at_ns = now_ns;
      path.activate_try_cnt = path.activate_try_cnt.saturating_add(1);
    }
  }
}

fn flush_probe<S: TxSink>(session: &mut MpSession, txo: &mut TxOut<S>, now: Instant, now_ns: u64) {
  if !session.is_active() {
    return;
  }
  let peer_mtu = session.peer_mtu();
  let head = HEADER_LEN + 11;
  for path_id in 0..session.path_li.len() {
    if txo.blocked() {
      return;
    }
    let target = {
      let Some(path) = session.path_li.get(path_id) else {
        continue;
      };
      if path.state != PathState::Active || path.reliable {
        continue;
      }
      let ceiling = session.cfg.mtu_ceiling(path.ipv6).min(peer_mtu);
      let amp_ok = anti_amp_ok(session, path, u64::from(ceiling));
      let path = &mut session.path_li[path_id];
      path.poll_blackhole(now_ns);
      if path.may_fragment || !amp_ok {
        None
      } else {
        let srtt = path.sensor.srtt();
        path.pmtud.poll(now_ns, ceiling, srtt)
      }
    };
    let Some(size) = target else {
      continue;
    };
    if usize::from(size) <= head {
      session.path_li[path_id].pmtud.abort();
      continue;
    }
    let Ok(token) = fresh_token() else {
      session.path_li[path_id].pmtud.abort();
      continue;
    };
    let pad = usize::from(size) - head;
    let frame_li = [Frame::PathProbe(PathProbe {
      token,
      pad_len: u16::try_from(pad).unwrap_or(u16::MAX),
    })];
    if !session.send_control_packet(path_id, PacketKind::PathProbe, &frame_li, now, txo) {
      session.path_li[path_id].pmtud.abort();
      if txo.blocked() {
        return;
      }
      continue;
    }
    session.path_li[path_id].pmtud.on_sent(size, token, now_ns);
  }
}

fn flush_pmtud_confirm<S: TxSink>(
  session: &mut MpSession,
  txo: &mut TxOut<S>,
  now: Instant,
  now_ns: u64,
) {
  if !session.is_active() {
    return;
  }
  let now_us = session.ts_us(now) & !PING_ECHO_BIT;
  for path_id in 0..session.path_li.len() {
    if txo.blocked() {
      return;
    }
    let need = session.path_li.get(path_id).is_some_and(|path| {
      path.state == PathState::Active
        && !path.reliable
        && path.pmtud.needs_small_probe(now_ns, now_us)
    });
    if !need {
      continue;
    }
    let ts = now_us.max(1);
    let frame_li = [Frame::Ping(ts)];
    if session.send_control_packet(path_id, PacketKind::Ping, &frame_li, now, txo)
      && let Some(path) = session.path_li.get_mut(path_id)
    {
      path.pmtud.note_small_probe_sent(ts);
    }
  }
}

fn flush_keepalive<S: TxSink>(
  session: &mut MpSession,
  txo: &mut TxOut<S>,
  now: Instant,
  now_ns: u64,
  budget: &mut LaneBudget,
) {
  if !session.is_active() || session.cfg.keepalive.is_zero() {
    return;
  }
  let idle = now.saturating_duration_since(session.last_xmit.max(session.last_ping));
  if idle < session.cfg.keepalive {
    return;
  }
  let Some(path_id) = best_path(
    session,
    PathPick {
      class: StreamClass::Control,
      need: HEADER_LEN + 8,
      min_mtu: 0,
      allow_hol: false,
    },
    now,
    now_ns,
    budget,
  ) else {
    return;
  };
  let ts = session.ts_us(now) & !PING_ECHO_BIT;
  let frame_li = [Frame::Ping(ts)];
  if session.send_control_packet(path_id, PacketKind::Ping, &frame_li, now, txo) {
    session.note_ping(now);
  }
}

/// Keeps every live lane's NAT binding warm and its RTT fresh.
///
/// The session keepalive only pings the single best path, so standby lanes go silent and
/// their NAT mappings expire; a later failover then lands on a cold, unusable lane. One tiny
/// `Ping` per idle lane per `cfg.keepalive` keeps the fallback immediately usable and gives
/// the scheduler a fresh per-lane RTT sample.
fn flush_lane_keepalive<S: TxSink>(
  session: &mut MpSession,
  txo: &mut TxOut<S>,
  now: Instant,
  now_ns: u64,
) {
  if !session.is_active() {
    return;
  }
  let ka_ns = u64::try_from(session.cfg.keepalive.as_nanos()).unwrap_or(u64::MAX);
  // `keepalive = 0` means "no lane keepalive"; without this guard every tick would be due.
  if ka_ns == 0 {
    return;
  }
  let ts = session.ts_us(now) & !PING_ECHO_BIT;
  for path_id in 0..session.path_li.len() {
    if txo.blocked() {
      return;
    }
    let due = {
      let Some(path) = session.path_li.get(path_id) else {
        continue;
      };
      if !path.state.is_live() {
        continue;
      }
      let last_activity = path.last_lane_activity_ns();
      now_ns.saturating_sub(last_activity) >= ka_ns
    };
    if !due {
      continue;
    }
    let frame_li = [Frame::Ping(ts)];
    // Budget exhaustion leaves the timestamp untouched so the next tick retries.
    if session.send_control_packet(path_id, PacketKind::Ping, &frame_li, now, txo)
      && let Some(path) = session.path_li.get_mut(path_id)
    {
      path.lane_ka_at_ns = now_ns;
    }
  }
}

fn fresh_token() -> Result<u64> {
  Ok(getrandom::u64()? | 1)
}
