use std::time::{Duration, Instant};

use super::{
  HighspeedState,
  filter::{
    BW_SLOT_SPAN_MIN, CRUISE_GAIN_PPM, DRAIN_GAIN_PPM, HsPhase, LADR_REPEAT_LOSS_MIN_PPM,
    LADR_REPEAT_THRESH, LADR_TRIM_PPM, LT_BW_SAFETY_DEN, LT_BW_SAFETY_NUM, LT_CLEAN_BASE_MAX_PPM,
    LT_CLIFF_DELTA_PPM, LT_CLIFF_LOSS_PPM, LT_COOLDOWN_SPAN, LT_HALF_SPAN_CEIL, LT_HALF_SPAN_FLOOR,
    LT_LIVE_MIN_BYTE, LT_LIVE_SPAN_FLOOR, LT_LOCK_MIN_ROUNDS, LT_LOCK_MIN_SPAN, LT_MIN_BYTE,
    LT_RAMP_BASE_MAX_PPM, LT_RAMP_CLIFF_PPM, LT_RAMP_DELTA_PPM, LT_REFINE_LOSS_PPM,
    LT_SAMPLE_SPAN_FLOOR, LT_SETTLE_FLOOR, LT_VERIFY_FAIL_PPM, STORM_LOSS_DELTA_PPM,
    VIVACE_GRAD_THRESH_PPM, VIVACE_QUEUE_FLOOR,
  },
};
use crate::{AckSample, CoreState, byte_per_sec, deadline, micro, mul_div};

impl HighspeedState {
  #[inline]
  pub(super) fn effective_bw(&self) -> u64 {
    if self.lt_is_locked && self.lt_bw > 0 {
      self.lt_bw
    } else {
      self.bw
    }
  }

  fn target_cwnd(&self, core: &CoreState) -> u64 {
    let floor = core.cfg.min_cwnd.max(1);
    let max = core.cfg.max_cwnd.max(floor);
    let bdp = mul_div(
      core.bdp_byte(self.effective_bw()),
      u64::from(core.tuning.cwnd_gain_ppm),
      1_000_000,
    );
    bdp.saturating_add(self.extra.value()).max(floor).min(max)
  }

  pub(super) fn grow_window(&mut self, core: &mut CoreState, sample: &AckSample) {
    if self.phase == HsPhase::ProbeRtt {
      return;
    }
    if self.phase == HsPhase::Startup {
      let acked = u64::from(sample.acked_byte);
      core.cwnd = core.cwnd.saturating_add(acked);
      return;
    }
    let target = self.target_cwnd(core);
    if target > core.cwnd && sample.acked_byte > 0 {
      let acked = u64::from(sample.acked_byte);
      let grow = (target - core.cwnd).min(acked);
      core.cwnd = core.cwnd.saturating_add(grow);
    }
  }

  pub(super) fn inflight_with_headroom(&self, core: &CoreState) -> u64 {
    if self.inflight_hi == u64::MAX {
      return u64::MAX;
    }
    let floor = core.cfg.min_cwnd.max(1);
    mul_div(
      self.inflight_hi,
      u64::from(core.tuning.headroom_ppm),
      1_000_000,
    )
    .max(floor)
  }

  pub(super) fn bound_cwnd(&mut self, core: &mut CoreState) {
    let cap = match self.phase {
      HsPhase::ProbeBwUp | HsPhase::ProbeBwRefill | HsPhase::Drain | HsPhase::Startup => {
        self.inflight_hi
      }
      HsPhase::ProbeBwDown | HsPhase::ProbeBwCruise | HsPhase::ProbeRtt => {
        self.inflight_with_headroom(core)
      }
    }
    .min(self.inflight_lo);
    if cap == u64::MAX {
      return;
    }
    let floor = core.cfg.min_cwnd.max(1);
    core.cwnd = core.cwnd.min(cap.max(floor));
  }

  pub(super) fn update_pacing(&mut self, core: &mut CoreState) {
    let phase_gain = match self.phase {
      HsPhase::Startup => core.tuning.startup_gain_ppm,
      HsPhase::Drain => DRAIN_GAIN_PPM,
      HsPhase::ProbeBwDown => core.tuning.down_gain_ppm,
      HsPhase::ProbeBwCruise | HsPhase::ProbeBwRefill | HsPhase::ProbeRtt => CRUISE_GAIN_PPM,
      HsPhase::ProbeBwUp => core.tuning.up_gain_ppm,
    };
    let scaled = mul_div(
      u64::from(core.cfg.pacing_gain_ppm),
      u64::from(phase_gain),
      1_000_000,
    );
    let gain = u32::try_from(scaled).unwrap_or(u32::MAX);
    let srtt_us = micro(core.srtt);
    let eff_bw = self.effective_bw();
    let min_floor = if srtt_us == 0 {
      0
    } else {
      mul_div(core.cfg.min_cwnd.max(1), 1_000_000, srtt_us)
    };
    let cwnd_rate = if srtt_us == 0 {
      0
    } else {
      mul_div(core.cwnd, 1_000_000, srtt_us)
    };
    if self.phase == HsPhase::Startup {
      if srtt_us == 0 && eff_bw == 0 {
        core.pace_from_cwnd(gain);
      } else if core.cwnd <= core.cfg.initial_cwnd.saturating_mul(2) {
        let base_bw = eff_bw.max(cwnd_rate);
        core.pacing_rate = mul_div(base_bw, u64::from(gain), 1_000_000).max(1);
      } else {
        let from_bw = mul_div(eff_bw.max(min_floor), u64::from(gain), 1_000_000);
        core.pacing_rate = from_bw.max(cwnd_rate).max(1);
      }
    } else {
      let mut base_bw = eff_bw.max(min_floor);
      let min_rtt = core.min_rtt();
      if self.phase != HsPhase::ProbeRtt && !min_rtt.is_zero() {
        let cwnd_cap = mul_div(byte_per_sec(core.cwnd, min_rtt), 5, 4).max(min_floor);
        base_bw = base_bw.min(cwnd_cap);
      }
      if base_bw > 0 {
        core.pacing_rate = mul_div(base_bw, u64::from(gain), 1_000_000).max(1);
      } else {
        core.pace_from_cwnd(gain);
      }
    }
  }

  pub(super) fn tighten_inflight_lo(&mut self, core: &mut CoreState, now: Instant) {
    let span = core.srtt.max(Duration::from_millis(10));
    if now.saturating_duration_since(self.lo_stamp) < span {
      return;
    }
    self.lo_stamp = now;
    self.queue_grad_ppm = 0;
    self.loss_delta_ppm = 0;
    self.repeat_loss_cnt = 0;
    let floor = core.cfg.min_cwnd.max(1);
    let base = core.cwnd.min(self.inflight_lo);
    self.inflight_lo = mul_div(base, u64::from(core.tuning.beta_ppm), 1_000_000).max(floor);
    core.cwnd = core.cwnd.min(self.inflight_lo);
  }

  pub(super) fn advance_loss_round(&mut self, core: &CoreState, now: Instant) {
    let span = core.srtt.max(Duration::from_millis(10));
    if now.saturating_duration_since(self.loss_round_stamp) < span {
      return;
    }
    self.loss_round_stamp = now;
    if core.loss_ppm >= core.tuning.loss_thresh_ppm {
      self.loss_streak = self.loss_streak.saturating_add(1);
    } else {
      self.loss_streak = 0;
    }
  }

  pub(super) fn back_down_inflight_hi(&mut self, core: &mut CoreState, now: Instant) {
    self.loss_streak = 0;
    let floor = core.cfg.min_cwnd.max(1);
    let base = core.cwnd.min(self.inflight_hi);
    self.inflight_hi = mul_div(base, u64::from(core.tuning.beta_ppm), 1_000_000).max(floor);
    self.inflight_lo = self.inflight_lo.min(self.inflight_hi);
    core.ssthresh = self.inflight_hi;
    core.cwnd = core.cwnd.min(self.inflight_hi).max(floor);
    match self.phase {
      HsPhase::Startup => self.enter_drain(core, now),
      HsPhase::ProbeBwUp => self.start_probe_down(core, now),
      _ => {}
    }
    self.update_pacing(core);
  }

  pub(super) fn maybe_trim_ladr_vivace(&mut self, core: &mut CoreState, now: Instant) {
    if self.phase == HsPhase::Startup {
      return;
    }
    let span = core.srtt.max(Duration::from_millis(10));
    if now.saturating_duration_since(self.lo_stamp) < span {
      return;
    }
    let min_rtt = core.min_rtt();
    let q_delay = core.queue_delay();
    let queue_spike = !min_rtt.is_zero()
      && q_delay >= VIVACE_QUEUE_FLOOR
      && q_delay > min_rtt / 3
      && self.queue_grad_ppm > VIVACE_GRAD_THRESH_PPM;
    let loss_jump =
      self.loss_delta_ppm >= STORM_LOSS_DELTA_PPM && core.loss_ppm >= core.tuning.loss_thresh_ppm;
    let repeat_burst =
      self.repeat_loss_cnt >= LADR_REPEAT_THRESH && core.loss_ppm >= LADR_REPEAT_LOSS_MIN_PPM;
    if !queue_spike && !loss_jump && !repeat_burst {
      return;
    }
    self.lo_stamp = now;
    self.queue_grad_ppm = 0;
    self.loss_delta_ppm = 0;
    self.repeat_loss_cnt = 0;
    let floor = core.cfg.min_cwnd.max(1);
    let trim_floor = if queue_spike {
      floor
    } else {
      core.bdp_byte(self.effective_bw()).max(floor)
    };
    let base = core.cwnd.min(self.inflight_lo);
    let trimmed = mul_div(base, LADR_TRIM_PPM, 1_000_000).max(trim_floor);
    self.inflight_lo = trimmed;
    core.cwnd = core.cwnd.min(trimmed).max(floor);
    if self.phase == HsPhase::ProbeBwUp && (queue_spike || loss_jump) {
      self.start_probe_down(core, now);
    }
    self.update_pacing(core);
  }

  fn live_lt_bw(&self, now: Instant) -> u64 {
    let cap = |rate: u64| if self.bw > 0 { rate.min(self.bw) } else { rate };
    let cur_rate = self.lt_interval_start.map_or(0, |start| {
      let elapsed = now.saturating_duration_since(start);
      let delta = self.lt_last_delivered.saturating_sub(self.lt_interval_base);
      if delta >= LT_LIVE_MIN_BYTE && elapsed >= LT_LIVE_SPAN_FLOOR {
        cap(byte_per_sec(delta, elapsed))
      } else {
        0
      }
    });
    let prev_rate = self.lt_prev_start.map_or(0, |start| {
      let elapsed = now.saturating_duration_since(start);
      let delta = self.lt_last_delivered.saturating_sub(self.lt_prev_base);
      if delta >= LT_MIN_BYTE && elapsed >= LT_LIVE_SPAN_FLOOR {
        cap(byte_per_sec(delta, elapsed))
      } else {
        0
      }
    });
    let live = cur_rate.max(prev_rate);
    if live > 0 {
      live
    } else {
      cap(self.lt_sustained_bw)
    }
  }

  pub(super) fn update_lt_sampler(
    &mut self,
    core: &CoreState,
    sample: &AckSample,
    app_limited: bool,
  ) {
    if self.lt_is_locked {
      self.lt_lock_acked = self
        .lt_lock_acked
        .saturating_add(u64::from(sample.acked_byte));
    }
    if app_limited {
      self.lt_interval_start = None;
      self.lt_prev_start = None;
      self.lt_sustained_bw = 0;
      return;
    }
    self.lt_last_delivered = sample.delivered;
    let Some(start) = self.lt_interval_start else {
      self.lt_interval_start = Some(sample.delivered_time);
      self.lt_interval_base = sample.delivered;
      return;
    };
    let elapsed = sample.delivered_time.saturating_duration_since(start);
    let delta = sample.delivered.saturating_sub(self.lt_interval_base);
    let half_span = (core.srtt / 2).clamp(LT_HALF_SPAN_FLOOR, LT_HALF_SPAN_CEIL);
    if elapsed >= half_span && delta >= LT_LIVE_MIN_BYTE {
      let (anchor_start, anchor_base) = self
        .lt_prev_start
        .map_or((start, self.lt_interval_base), |prev_start| {
          (prev_start, self.lt_prev_base)
        });
      let span = sample
        .delivered_time
        .saturating_duration_since(anchor_start);
      let span_delta = sample.delivered.saturating_sub(anchor_base);
      let rate = byte_per_sec(span_delta, span);
      if rate > 0 {
        self.lt_sustained_bw = rate;
      }
      self.lt_prev_start = self.lt_interval_start;
      self.lt_prev_base = self.lt_interval_base;
      self.lt_interval_start = Some(sample.delivered_time);
      self.lt_interval_base = sample.delivered;
    }
  }

  pub(super) fn maybe_lock_policer(&mut self, core: &mut CoreState, now: Instant) {
    if self.lt_is_locked || now < self.lt_cooldown_until || self.prev_round_srtt_us == 0 {
      return;
    }
    let live = self.live_lt_bw(now);
    let measured = if live > 0 {
      live
    } else {
      mul_div(self.bw, 75, 100)
    };
    if measured == 0 {
      return;
    }
    let min_rtt = core.min_rtt();
    let q_delay = core.queue_delay();
    let queueing = !min_rtt.is_zero() && q_delay >= VIVACE_QUEUE_FLOOR && q_delay > min_rtt / 3;
    if queueing {
      return;
    }
    let (live_ppm, live_total) = core.live_round_loss();
    let base_ppm = core.base_loss_ppm();
    let clean_cliff = base_ppm <= LT_CLEAN_BASE_MAX_PPM
      && live_ppm >= LT_CLIFF_LOSS_PPM
      && live_ppm.saturating_sub(base_ppm) >= LT_CLIFF_DELTA_PPM;
    let ramp_cliff = base_ppm <= LT_RAMP_BASE_MAX_PPM
      && live_ppm >= LT_RAMP_CLIFF_PPM
      && live_ppm.saturating_sub(base_ppm) >= LT_RAMP_DELTA_PPM
      && core.pacing_rate >= mul_div(measured, 13, 10);
    let trigger = live_total >= LT_MIN_BYTE && (clean_cliff || ramp_cliff);
    if !trigger {
      return;
    }
    let locked = mul_div(measured, LT_BW_SAFETY_NUM, LT_BW_SAFETY_DEN).max(1);
    self.pre_lt_bw = self.bw.max(measured);
    self.pre_lt_inflight_hi = self.inflight_hi;
    self.pre_lt_phase = self.phase;
    self.bw = locked;
    self.lt_is_locked = true;
    self.lt_bw = locked;
    self.lt_lock_stamp = now;
    self.lt_verify_stamp = now;
    let settle = core.srtt.saturating_mul(2).max(LT_SETTLE_FLOOR);
    self.lt_settle_until = deadline(now, settle);
    self.lt_lock_rounds = 0;
    self.lt_lock_refines = 0;
    self.lt_lock_acked = 0;
    self.lt_lock_lost = 0;
    let floor = core.cfg.min_cwnd.max(1);
    let cap = self.target_cwnd(core).max(floor);
    core.cwnd = core.cwnd.min(cap);
    let pipe_ceil = core.bdp_byte(locked).max(floor).saturating_mul(3) / 2;
    if core.inflight > pipe_ceil {
      self.set_phase(core, HsPhase::Drain);
    } else {
      self.set_phase(core, HsPhase::ProbeBwCruise);
    }
    self.cycle_stamp = now;
    self.update_pacing(core);
  }

  pub(super) fn verify_lt_lock(&mut self, core: &mut CoreState, now: Instant) {
    if !self.lt_is_locked {
      return;
    }
    if self.phase == HsPhase::Drain || core.inflight > self.target_cwnd(core) {
      let settle = core.srtt.saturating_mul(2).max(LT_SETTLE_FLOOR);
      self.lt_settle_until = deadline(now, settle);
      self.lt_lock_acked = 0;
      self.lt_lock_lost = 0;
      self.lt_verify_stamp = now;
      return;
    }
    self.lt_lock_rounds = self.lt_lock_rounds.saturating_add(1);
    if now < self.lt_settle_until {
      self.lt_lock_acked = 0;
      self.lt_lock_lost = 0;
      self.lt_verify_stamp = now;
      return;
    }
    let elapsed = now.saturating_duration_since(self.lt_verify_stamp);
    let total = self.lt_lock_acked.saturating_add(self.lt_lock_lost);
    let verify_span = core.srtt.max(LT_SAMPLE_SPAN_FLOOR);
    if total >= LT_MIN_BYTE && elapsed >= verify_span {
      let post_bw = byte_per_sec(self.lt_lock_acked, elapsed);
      let loss_ppm =
        u32::try_from(mul_div(self.lt_lock_lost, 1_000_000, total)).unwrap_or(1_000_000);
      self.lt_lock_acked = 0;
      self.lt_lock_lost = 0;
      self.lt_verify_stamp = now;
      if self.lt_lock_refines == 0 && loss_ppm >= LT_REFINE_LOSS_PPM {
        self.lt_lock_refines = 1;
        let cap_step = mul_div(self.lt_bw, 88, 100);
        let floor_step = mul_div(self.lt_bw, 70, 100);
        let by_post = if post_bw > 0 {
          mul_div(post_bw, LT_BW_SAFETY_NUM, LT_BW_SAFETY_DEN)
        } else {
          cap_step
        };
        let refined = cap_step.min(by_post).max(floor_step).max(1);
        self.lt_bw = refined;
        self.bw = refined;
        let settle = core.srtt.saturating_mul(2).max(LT_SETTLE_FLOOR);
        self.lt_settle_until = deadline(now, settle);
        let floor = core.cfg.min_cwnd.max(1);
        let cap = self.target_cwnd(core).max(floor);
        core.cwnd = core.cwnd.min(cap);
        let pipe_ceil = core.bdp_byte(refined).max(floor).saturating_mul(3) / 2;
        if core.inflight > pipe_ceil {
          self.set_phase(core, HsPhase::Drain);
        } else {
          self.set_phase(core, HsPhase::ProbeBwCruise);
        }
        self.update_pacing(core);
        return;
      }
      if self.lt_lock_refines >= 1 && loss_ppm >= LT_VERIFY_FAIL_PPM {
        let slot_span = core.srtt.max(BW_SLOT_SPAN_MIN);
        let restored = self.pre_lt_bw.max(self.lt_sustained_bw);
        if restored > 0 {
          self.bw = self.bw_win.record(restored, slot_span, now);
        }
        self.inflight_hi = self.inflight_hi.max(self.pre_lt_inflight_hi);
        let resume_startup = self.pre_lt_phase == HsPhase::Startup;
        self.lt_is_locked = false;
        self.lt_bw = 0;
        self.pre_lt_bw = 0;
        self.pre_lt_inflight_hi = u64::MAX;
        self.pre_lt_phase = HsPhase::Startup;
        self.lt_lock_rounds = 0;
        self.lt_lock_refines = 0;
        self.lt_settle_until = now;
        self.lt_interval_start = None;
        self.lt_interval_base = 0;
        self.lt_prev_start = None;
        self.lt_prev_base = 0;
        self.lt_sustained_bw = 0;
        self.lt_cooldown_until = deadline(now, LT_COOLDOWN_SPAN);
        if resume_startup {
          self.set_phase(core, HsPhase::Startup);
        }
        self.update_pacing(core);
        return;
      }
    }
    if self.lt_lock_rounds >= LT_LOCK_MIN_ROUNDS
      && now.saturating_duration_since(self.lt_lock_stamp) >= LT_LOCK_MIN_SPAN
    {
      self.lt_is_locked = false;
      self.lt_bw = 0;
      self.pre_lt_bw = 0;
      self.pre_lt_inflight_hi = u64::MAX;
      self.pre_lt_phase = HsPhase::Startup;
      self.lt_lock_rounds = 0;
      self.lt_lock_refines = 0;
      self.lt_settle_until = now;
      self.lt_interval_start = None;
      self.lt_interval_base = 0;
      self.lt_prev_start = None;
      self.lt_prev_base = 0;
      self.lt_sustained_bw = 0;
      self.update_pacing(core);
    }
  }
}
