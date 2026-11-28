use std::time::Duration;

use super::{
  HighspeedState, UNSET_US,
  filter::{
    CRUISE_GAIN_PPM, DRAIN_GAIN_PPM, HsPhase, INFLIGHT_LO_RECOVER_DIV, LADR_REPEAT_LOSS_MIN_PPM,
    LADR_REPEAT_THRESH, LADR_TRIM_PPM, LT_BW_SAFETY_DEN, LT_BW_SAFETY_NUM, LT_CLEAN_BASE_MAX_PPM,
    LT_CLIFF_DELTA_PPM, LT_CLIFF_LOSS_PPM, LT_HALF_SPAN_CEIL_US, LT_HALF_SPAN_FLOOR_US,
    LT_LIVE_MIN_BYTE, LT_LIVE_SPAN_FLOOR_US, LT_LOCK_MIN_ROUNDS, LT_MIN_BYTE, LT_PROBE_STEP_MAX,
    LT_RAMP_BASE_MAX_PPM, LT_RAMP_CLIFF_PPM, LT_RAMP_DELTA_PPM, LT_REFINE_LOSS_PPM,
    LT_SAMPLE_SPAN_FLOOR_US, LT_VERIFY_FAIL_PPM, RANDOM_LOSS_CAP_PPM, RANDOM_LOSS_GAIN_MAX,
    RANDOM_LOSS_QUEUE_MAX_US, STORM_LOSS_DELTA_PPM, VIVACE_GRAD_THRESH_PPM, VIVACE_QUEUE_FLOOR_US,
  },
  us_to_ms,
};
use crate::{AckSample, CoreState, MSS_BYTE, byte_per_sec, micro, mul_div, mul_div_ppm};

const LT_SETTLE_FLOOR_MS: u64 = 30;
const LT_LOCK_MIN_SPAN_MS: u64 = 3_000;
const LT_COOLDOWN_SPAN_MS: u64 = 4_000;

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
    let bdp = mul_div_ppm(
      core.bdp_byte(self.effective_bw()),
      u64::from(core.tuning.cwnd_gain_ppm),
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
    mul_div_ppm(self.inflight_hi, u64::from(core.tuning.headroom_ppm)).max(floor)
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
    let scaled = mul_div_ppm(u64::from(core.cfg.pacing_gain_ppm), u64::from(phase_gain));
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
        core.set_pacing_rate(mul_div_ppm(base_bw, u64::from(gain)).max(1));
      } else {
        let from_bw = mul_div_ppm(eff_bw.max(min_floor), u64::from(gain));
        core.set_pacing_rate(from_bw.max(cwnd_rate).max(1));
      }
    } else {
      let mut base_bw = eff_bw.max(min_floor);
      if !self.lt_is_locked
        && self.random_loss_ppm > 0
        && micro(core.queue_delay()) < RANDOM_LOSS_QUEUE_MAX_US
      {
        let loss = u64::from(self.random_loss_ppm.min(RANDOM_LOSS_CAP_PPM));
        let factor = mul_div(1_000_000, 1_000_000, 1_000_000 - loss).min(RANDOM_LOSS_GAIN_MAX);
        base_bw = mul_div_ppm(base_bw, factor);
      }
      let min_rtt = core.min_rtt();
      if self.phase != HsPhase::ProbeRtt && !min_rtt.is_zero() {
        let cwnd_cap = mul_div(byte_per_sec(core.cwnd, min_rtt), 5, 4).max(min_floor);
        base_bw = base_bw.min(cwnd_cap);
      }
      if base_bw > 0 {
        core.set_pacing_rate(mul_div_ppm(base_bw, u64::from(gain)).max(1));
      } else {
        core.pace_from_cwnd(gain);
      }
    }
  }

  /// Relaxes a loss-trimmed `inflight_lo` on a loss-free round so a single
  /// congestion event cannot ratchet the rate down for the rest of the flow.
  pub(super) fn recover_inflight_lo(&mut self, core: &CoreState) {
    if self.inflight_lo == u64::MAX || core.loss_ppm >= core.tuning.loss_thresh_ppm {
      return;
    }
    let floor = core.cfg.min_cwnd.max(1);
    let ceiling = self.inflight_with_headroom(core);
    if ceiling == u64::MAX {
      self.inflight_lo = u64::MAX;
      return;
    }
    let step = (self.inflight_lo / INFLIGHT_LO_RECOVER_DIV).max(MSS_BYTE);
    self.inflight_lo = self.inflight_lo.saturating_add(step);
    if self.inflight_lo >= ceiling {
      self.inflight_lo = u64::MAX;
    } else {
      self.inflight_lo = self.inflight_lo.max(floor);
    }
  }

  pub(super) fn tighten_inflight_lo(&mut self, core: &mut CoreState, now_ms: u64) {
    let span_ms = us_to_ms(micro(core.srtt)).max(10);
    if now_ms.saturating_sub(self.lo_stamp_ms) < span_ms {
      return;
    }
    self.lo_stamp_ms = now_ms;
    self.queue_grad_ppm = 0;
    self.loss_delta_ppm = 0;
    self.repeat_loss_cnt = 0;
    let floor = core.cfg.min_cwnd.max(1);
    let base = core.cwnd.min(self.inflight_lo);
    self.inflight_lo = mul_div_ppm(base, u64::from(core.tuning.beta_ppm)).max(floor);
    core.cwnd = core.cwnd.min(self.inflight_lo);
  }

  pub(super) fn advance_loss_round(&mut self, core: &CoreState, now_ms: u64) {
    let span_ms = us_to_ms(micro(core.srtt)).max(10);
    if now_ms.saturating_sub(self.loss_round_stamp_ms) < span_ms {
      return;
    }
    self.loss_round_stamp_ms = now_ms;
    if core.loss_ppm >= core.tuning.loss_thresh_ppm {
      self.loss_streak = self.loss_streak.saturating_add(1);
    } else {
      self.loss_streak = 0;
    }
  }

  pub(super) fn back_down_inflight_hi(&mut self, core: &mut CoreState, now_ms: u64) {
    self.loss_streak = 0;
    let floor = core.cfg.min_cwnd.max(1);
    let base = core.cwnd.min(self.inflight_hi);
    self.inflight_hi = mul_div_ppm(base, u64::from(core.tuning.beta_ppm)).max(floor);
    self.inflight_lo = self.inflight_lo.min(self.inflight_hi);
    core.ssthresh = self.inflight_hi;
    core.cwnd = core.cwnd.min(self.inflight_hi).max(floor);
    match self.phase {
      HsPhase::Startup => self.enter_drain(core, now_ms),
      HsPhase::ProbeBwUp => self.start_probe_down(core, now_ms),
      _ => {}
    }
    self.update_pacing(core);
  }

  pub(super) fn maybe_trim_ladr_vivace(&mut self, core: &mut CoreState, now_us: u64) {
    if self.phase == HsPhase::Startup {
      return;
    }
    let now_ms = us_to_ms(now_us);
    let span_ms = us_to_ms(micro(core.srtt)).max(10);
    if now_ms.saturating_sub(self.lo_stamp_ms) < span_ms {
      return;
    }
    let min_rtt_us = micro(core.min_rtt());
    let q_delay_us = micro(core.queue_delay());
    let queue_spike = min_rtt_us > 0
      && q_delay_us >= VIVACE_QUEUE_FLOOR_US
      && q_delay_us > min_rtt_us / 3
      && self.queue_grad_ppm > VIVACE_GRAD_THRESH_PPM;
    let queue_rising = min_rtt_us > 0 && q_delay_us >= RANDOM_LOSS_QUEUE_MAX_US;
    let loss_jump = queue_rising
      && self.loss_delta_ppm >= STORM_LOSS_DELTA_PPM
      && core.loss_ppm >= core.tuning.loss_thresh_ppm;
    let repeat_burst = u32::from(self.repeat_loss_cnt) >= LADR_REPEAT_THRESH
      && core.loss_ppm >= LADR_REPEAT_LOSS_MIN_PPM;
    if !queue_spike && !loss_jump && !repeat_burst {
      return;
    }
    self.lo_stamp_ms = now_ms;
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
    let trimmed = mul_div_ppm(base, LADR_TRIM_PPM).max(trim_floor);
    self.inflight_lo = trimmed;
    core.cwnd = core.cwnd.min(trimmed).max(floor);
    if self.phase == HsPhase::ProbeBwUp && (queue_spike || loss_jump) {
      self.start_probe_down(core, now_ms);
    }
    self.update_pacing(core);
  }

  fn live_lt_bw(&self, now_us: u64) -> u64 {
    let cap = |rate: u64| if self.bw > 0 { rate.min(self.bw) } else { rate };
    let cur_rate = if self.lt_interval_start_us != UNSET_US {
      let elapsed_us = now_us.saturating_sub(self.lt_interval_start_us);
      let delta = self.lt_last_delivered.saturating_sub(self.lt_interval_base);
      if delta >= LT_LIVE_MIN_BYTE && elapsed_us >= LT_LIVE_SPAN_FLOOR_US {
        cap(byte_per_sec(delta, Duration::from_micros(elapsed_us)))
      } else {
        0
      }
    } else {
      0
    };
    let prev_rate = if self.lt_prev_start_us != UNSET_US {
      let elapsed_us = now_us.saturating_sub(self.lt_prev_start_us);
      let delta = self.lt_last_delivered.saturating_sub(self.lt_prev_base);
      if delta >= LT_MIN_BYTE && elapsed_us >= LT_LIVE_SPAN_FLOOR_US {
        cap(byte_per_sec(delta, Duration::from_micros(elapsed_us)))
      } else {
        0
      }
    } else {
      0
    };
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
      self.lt_lock_acked = self.lt_lock_acked.saturating_add(sample.acked_byte);
    }
    if app_limited {
      self.lt_interval_start_us = UNSET_US;
      self.lt_prev_start_us = UNSET_US;
      self.lt_sustained_bw = 0;
      return;
    }
    let deliv_us = core.rel_us(sample.delivered_time);
    self.lt_last_delivered = sample.delivered;
    if self.lt_interval_start_us == UNSET_US {
      self.lt_interval_start_us = deliv_us;
      self.lt_interval_base = sample.delivered;
      return;
    }
    let start_us = self.lt_interval_start_us;
    let elapsed_us = deliv_us.saturating_sub(start_us);
    let delta = sample.delivered.saturating_sub(self.lt_interval_base);
    let half_span_us = (micro(core.srtt) / 2).clamp(LT_HALF_SPAN_FLOOR_US, LT_HALF_SPAN_CEIL_US);
    if elapsed_us >= half_span_us && delta >= LT_LIVE_MIN_BYTE {
      let (anchor_start_us, anchor_base) = if self.lt_prev_start_us != UNSET_US {
        (self.lt_prev_start_us, self.lt_prev_base)
      } else {
        (start_us, self.lt_interval_base)
      };
      let span_us = deliv_us.saturating_sub(anchor_start_us);
      let span_delta = sample.delivered.saturating_sub(anchor_base);
      let rate = byte_per_sec(span_delta, Duration::from_micros(span_us));
      if rate > 0 {
        self.lt_sustained_bw = rate;
      }
      self.lt_prev_start_us = self.lt_interval_start_us;
      self.lt_prev_base = self.lt_interval_base;
      self.lt_interval_start_us = deliv_us;
      self.lt_interval_base = sample.delivered;
    }
  }

  pub(super) fn maybe_lock_policer(&mut self, core: &mut CoreState, now_us: u64) {
    let now_ms = us_to_ms(now_us);
    if self.lt_is_locked || now_ms < self.lt_cooldown_until_ms || self.prev_round_srtt_us == 0 {
      return;
    }
    let live = self.live_lt_bw(now_us);
    let measured = if live > 0 {
      live
    } else {
      mul_div(self.bw, 75, 100)
    };
    if measured == 0 {
      return;
    }
    let min_rtt_us = micro(core.min_rtt());
    let q_delay_us = micro(core.queue_delay());
    let queueing =
      min_rtt_us > 0 && q_delay_us >= VIVACE_QUEUE_FLOOR_US && q_delay_us > min_rtt_us / 3;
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
    self.random_loss_ppm = 0;
    self.lt_bw = locked;
    self.lt_lock_stamp_ms = now_ms;
    self.lt_verify_stamp_us = now_us;
    let settle_ms = us_to_ms(micro(core.srtt).saturating_mul(2)).max(LT_SETTLE_FLOOR_MS);
    self.lt_settle_until_ms = now_ms.saturating_add(settle_ms);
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
    self.cycle_stamp_ms = now_ms;
    self.update_pacing(core);
  }

  pub(super) fn verify_lt_lock(&mut self, core: &mut CoreState, now_us: u64) {
    if !self.lt_is_locked {
      return;
    }
    let now_ms = us_to_ms(now_us);
    if self.phase == HsPhase::Drain || core.inflight > self.target_cwnd(core) {
      let settle_ms = us_to_ms(micro(core.srtt).saturating_mul(2)).max(LT_SETTLE_FLOOR_MS);
      self.lt_settle_until_ms = now_ms.saturating_add(settle_ms);
      self.lt_lock_acked = 0;
      self.lt_lock_lost = 0;
      self.lt_verify_stamp_us = now_us;
      return;
    }
    self.lt_lock_rounds = self.lt_lock_rounds.saturating_add(1);
    if now_ms < self.lt_settle_until_ms {
      self.lt_lock_acked = 0;
      self.lt_lock_lost = 0;
      self.lt_verify_stamp_us = now_us;
      return;
    }
    let elapsed_us = now_us.saturating_sub(self.lt_verify_stamp_us);
    let total = u64::from(self.lt_lock_acked).saturating_add(u64::from(self.lt_lock_lost));
    let verify_span_us = micro(core.srtt).max(LT_SAMPLE_SPAN_FLOOR_US);
    if total >= LT_MIN_BYTE && elapsed_us >= verify_span_us {
      let post_bw = byte_per_sec(
        u64::from(self.lt_lock_acked),
        Duration::from_micros(elapsed_us),
      );
      let loss_ppm =
        u32::try_from(mul_div(u64::from(self.lt_lock_lost), 1_000_000, total)).unwrap_or(1_000_000);
      self.lt_lock_acked = 0;
      self.lt_lock_lost = 0;
      self.lt_verify_stamp_us = now_us;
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
        let settle_ms = us_to_ms(micro(core.srtt).saturating_mul(2)).max(LT_SETTLE_FLOOR_MS);
        self.lt_settle_until_ms = now_ms.saturating_add(settle_ms);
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
        let restored = self.pre_lt_bw.max(self.lt_sustained_bw);
        if restored > 0 {
          self.record_bw(core, restored, now_us);
        }
        self.release_lock(core, now_us, false);
        return;
      }
    }
    if self.lt_lock_rounds >= LT_LOCK_MIN_ROUNDS
      && now_ms.saturating_sub(self.lt_lock_stamp_ms) >= LT_LOCK_MIN_SPAN_MS
    {
      self.release_lock(core, now_us, true);
    }
  }

  fn release_lock(&mut self, core: &mut CoreState, now_us: u64, probe: bool) {
    let now_ms = us_to_ms(now_us);
    let pre_bw = self.pre_lt_bw;
    let base = self.lt_bw.max(self.bw);
    let pre_phase = self.pre_lt_phase;
    let pre_hi = self.pre_lt_inflight_hi;
    let target = pre_bw.max(base);
    self.lt_is_locked = false;
    self.random_loss_ppm = 0;
    self.lt_bw = 0;
    self.lt_lock_rounds = 0;
    self.lt_lock_refines = 0;
    self.lt_settle_until_ms = now_ms;
    self.lt_interval_start_us = UNSET_US;
    self.lt_interval_base = 0;
    self.lt_prev_start_us = UNSET_US;
    self.lt_prev_base = 0;
    self.lt_sustained_bw = 0;
    self.lt_cooldown_until_ms = now_ms.saturating_add(LT_COOLDOWN_SPAN_MS);
    self.pre_lt_bw = 0;
    self.pre_lt_inflight_hi = u64::MAX;
    self.pre_lt_phase = HsPhase::Startup;
    self.inflight_hi = self.inflight_hi.max(pre_hi);
    let mul = u64::from(u32::from(self.lt_probe_mul).clamp(1, LT_PROBE_STEP_MAX));
    if probe {
      let raw_step = mul_div(base.max(1), mul, 1);
      let step = if pre_bw > mul_div(base.max(1), 5, 4) {
        raw_step.min(target.max(1))
      } else {
        raw_step
      };
      self.record_bw(core, step, now_us);
      self.lt_probe_mul = if step >= target && pre_bw > base {
        1
      } else {
        let next = u32::from(self.lt_probe_mul).saturating_mul(2);
        if next > LT_PROBE_STEP_MAX {
          1
        } else {
          next as u8
        }
      };
      if pre_phase == HsPhase::Startup {
        self.set_phase(core, HsPhase::Startup);
      } else {
        self.set_phase(core, HsPhase::ProbeBwUp);
        self.start_probe_up(core);
      }
    } else {
      self.lt_probe_mul = 1;
      if pre_phase == HsPhase::Startup {
        self.set_phase(core, HsPhase::Startup);
      }
    }
    self.update_pacing(core);
  }
}
