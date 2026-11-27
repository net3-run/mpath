use std::time::{Duration, Instant};

use super::{
  HighspeedState,
  filter::{
    BW_SAMPLE_MIN_CEIL, BW_SAMPLE_MIN_FLOOR, BW_SLOT_SPAN_MIN, FULL_BW_STEP_MAX, HsPhase,
    IDLE_INTERVAL, LT_MIN_BYTE, LT_SETTLE_FLOOR, MIN_RTT_WINDOW, PROBE_RTT_SPAN, PROBE_UP_STEP_CAP,
    PROBE_WAIT, RANDOM_LOSS_MAX_PPM, RANDOM_LOSS_QUEUE_MAX, RANDOM_LOSS_REPEAT_MAX,
    RANDOM_LOSS_SPIKE_DELTA_PPM, STARTUP_POLICER_LOSS_PPM, STARTUP_QUEUE_LOSS_PPM,
    STORM_LOSS_DELTA_PPM, UP_SPAN_MAX, VIVACE_QUEUE_FLOOR, bw_grew,
  },
};
use crate::{
  AckSample, CongestionState, CoreState, MSS_BYTE, byte_per_sec, deadline, micro, mul_div,
};

impl HighspeedState {
  pub(super) fn set_phase(&mut self, core: &mut CoreState, phase: HsPhase) {
    self.phase = phase;
    core.state = match phase {
      HsPhase::Startup => CongestionState::SlowStart,
      HsPhase::ProbeRtt => CongestionState::ProbeRtt,
      _ => CongestionState::ProbeBw,
    };
  }

  pub(super) fn advance_round(&mut self, core: &CoreState, now: Instant) {
    let span = core.srtt.max(Duration::from_millis(1));
    self.round_start = now.saturating_duration_since(self.round_stamp) >= span;
    if self.round_start {
      self.round_stamp = now;
      let cur_srtt_us = micro(core.srtt);
      let min_rtt_us = micro(core.min_rtt()).max(1);
      self.queue_grad_ppm = if self.prev_round_srtt_us > 0 {
        let diff = i128::from(cur_srtt_us) - i128::from(self.prev_round_srtt_us);
        let grad = (diff * 1_000_000) / i128::from(min_rtt_us);
        i32::try_from(grad.clamp(i128::from(i32::MIN), i128::from(i32::MAX))).unwrap_or(0)
      } else {
        0
      };
      self.loss_delta_ppm = (i64::from(core.loss_ppm) - i64::from(self.prev_round_loss_ppm)) as i32;
      // Steady low/moderate loss without a rising queue is random: retransmission
      // repairs it and pacing compensates it. Spikes, repeat bursts, extreme loss,
      // or an active/cooldown policer lock must never self-amplify via speed boost.
      let queue_free = core.queue_delay() < RANDOM_LOSS_QUEUE_MAX && self.queue_grad_ppm <= 0;
      let policer_safe = !self.lt_is_locked
        && now >= self.lt_cooldown_until
        && core.loss_ppm <= RANDOM_LOSS_MAX_PPM
        && self.loss_delta_ppm < RANDOM_LOSS_SPIKE_DELTA_PPM
        && self.repeat_loss_cnt < RANDOM_LOSS_REPEAT_MAX;
      self.random_loss_ppm = if queue_free && policer_safe {
        core.loss_ppm
      } else {
        0
      };
      self.prev_round_srtt_us = cur_srtt_us;
      self.prev_round_loss_ppm = core.loss_ppm;
    }
  }

  pub(super) fn record_bw(&mut self, core: &CoreState, estimate: u64, now: Instant) {
    let slot_span = core.srtt.max(BW_SLOT_SPAN_MIN);
    self.bw = self.bw_win.record(estimate, slot_span, now);
  }

  pub(super) fn update_bw(&mut self, core: &CoreState, sample: &AckSample, app_limited: bool) {
    let min_span = (core.min_rtt() / 8).clamp(BW_SAMPLE_MIN_FLOOR, BW_SAMPLE_MIN_CEIL);
    let Some(prev_at) = self.last_delivered_time else {
      self.last_delivered = sample.delivered;
      self.last_delivered_time = Some(sample.delivered_time);
      if !app_limited && sample.acked_byte > 0 && !sample.rtt.is_zero() {
        let estimate = byte_per_sec(u64::from(sample.acked_byte), sample.rtt);
        if estimate > 0 {
          self.record_bw(core, estimate, sample.delivered_time);
        }
      }
      return;
    };
    let interval = sample.delivered_time.saturating_duration_since(prev_at);
    if app_limited || interval > IDLE_INTERVAL {
      self.last_delivered = sample.delivered;
      self.last_delivered_time = Some(sample.delivered_time);
      if !app_limited && self.bw == 0 && sample.acked_byte > 0 && !sample.rtt.is_zero() {
        let estimate = byte_per_sec(u64::from(sample.acked_byte), sample.rtt);
        if estimate > 0 {
          self.record_bw(core, estimate, sample.delivered_time);
        }
      }
      return;
    }
    if interval < min_span {
      return;
    }
    let delivered = sample.delivered.saturating_sub(self.last_delivered);
    self.last_delivered = sample.delivered;
    self.last_delivered_time = Some(sample.delivered_time);
    if delivered > 0 {
      let mut estimate = byte_per_sec(delivered, interval);
      let min_rtt = core.min_rtt();
      if !min_rtt.is_zero() && interval < min_rtt {
        let pipe_byte = core
          .cwnd
          .max(core.inflight.saturating_add(u64::from(sample.acked_byte)));
        let max_bw = mul_div(byte_per_sec(pipe_byte, min_rtt), 5, 4).max(1);
        estimate = estimate.min(max_bw);
      }
      if estimate > 0 {
        self.record_bw(core, estimate, sample.delivered_time);
      }
    }
  }

  pub(super) fn update_min_rtt(&mut self, core: &mut CoreState, now: Instant, rtt: Duration) {
    let win_expired = now.saturating_duration_since(self.rtt_win_stamp) >= MIN_RTT_WINDOW;
    if !rtt.is_zero() && (rtt < self.rtt_win || win_expired) {
      self.rtt_win = rtt;
      self.rtt_win_stamp = now;
    }
    if self.rtt_win == Duration::MAX {
      return;
    }
    let stale = now.saturating_duration_since(self.rtt_stamp) >= MIN_RTT_WINDOW;
    if self.rtt_win <= core.min_rtt() || stale {
      core.min_rtt = Some(self.rtt_win);
      self.rtt_stamp = self.rtt_win_stamp;
    }
  }

  pub(super) fn update_extra(&mut self, core: &CoreState, sample: &AckSample, app_limited: bool) {
    self.extra.update(
      sample.now,
      sample.acked_byte,
      self.effective_bw(),
      core.cwnd,
      self.round_start,
      app_limited,
    );
  }

  pub(super) fn check_startup(&mut self, core: &mut CoreState, now: Instant, app_limited: bool) {
    let bw = self.effective_bw();
    if self.phase != HsPhase::Startup || app_limited || bw == 0 || !self.round_start {
      return;
    }
    let (win_ppm, win_total) = core.round_loss();
    let min_rtt = core.min_rtt();
    let q_delay = core.queue_delay();
    let queue_buildup_loss = !min_rtt.is_zero()
      && q_delay >= VIVACE_QUEUE_FLOOR
      && q_delay > min_rtt / 2
      && win_ppm >= STARTUP_QUEUE_LOSS_PPM;
    let policer_cliff_loss = win_total >= LT_MIN_BYTE
      && win_ppm >= STARTUP_POLICER_LOSS_PPM
      && (self.loss_delta_ppm >= STORM_LOSS_DELTA_PPM || !bw_grew(self.full_bw, bw));
    if queue_buildup_loss || policer_cliff_loss {
      self.enter_drain(core, now);
      return;
    }
    if bw_grew(self.full_bw, bw) {
      self.full_bw = bw;
      self.full_bw_step = 0;
      return;
    }
    self.full_bw_step = self.full_bw_step.saturating_add(1);
    if self.full_bw_step >= FULL_BW_STEP_MAX {
      self.enter_drain(core, now);
    }
  }

  pub(super) fn check_drain(&mut self, core: &mut CoreState, now: Instant) {
    if self.phase != HsPhase::Drain {
      return;
    }
    let pipe = core
      .bdp_byte(self.effective_bw())
      .max(core.cfg.min_cwnd.max(1));
    if core.inflight <= pipe {
      if self.lt_is_locked {
        self.set_phase(core, HsPhase::ProbeBwCruise);
        self.cycle_stamp = now;
        let settle = core.srtt.saturating_mul(2).max(LT_SETTLE_FLOOR);
        self.lt_settle_until = deadline(now, settle);
        self.lt_verify_stamp = now;
        self.lt_lock_acked = 0;
        self.lt_lock_lost = 0;
      } else {
        self.start_probe_down(core, now);
      }
    }
  }

  pub(super) fn start_probe_down(&mut self, core: &mut CoreState, now: Instant) {
    self.set_phase(core, HsPhase::ProbeBwDown);
    self.cycle_stamp = now;
  }

  fn start_probe_refill(&mut self, core: &mut CoreState, now: Instant) {
    self.inflight_lo = u64::MAX;
    self.set_phase(core, HsPhase::ProbeBwRefill);
    self.cycle_stamp = now;
  }

  pub(super) fn enter_drain(&mut self, core: &mut CoreState, now: Instant) {
    let floor = core.cfg.min_cwnd.max(1);
    let filled = core.cwnd.max(core.bdp_byte(self.effective_bw()));
    self.inflight_hi = self.inflight_hi.min(filled).max(floor);
    self.set_phase(core, HsPhase::Drain);
    self.cycle_stamp = now;
    self.update_pacing(core);
  }

  pub(super) fn update_probe_bw(
    &mut self,
    core: &mut CoreState,
    now: Instant,
    acked: u64,
    app_limited: bool,
  ) {
    match self.phase {
      HsPhase::ProbeBwDown => {
        if !self.lt_is_locked && now.saturating_duration_since(self.cycle_stamp) >= PROBE_WAIT {
          self.start_probe_refill(core, now);
        } else {
          let pipe = core
            .bdp_byte(self.effective_bw())
            .max(core.cfg.min_cwnd.max(1));
          if core.inflight <= pipe && core.cwnd <= self.inflight_with_headroom(core) {
            self.set_phase(core, HsPhase::ProbeBwCruise);
          }
        }
      }
      HsPhase::ProbeBwCruise => {
        if !self.lt_is_locked && now.saturating_duration_since(self.cycle_stamp) >= PROBE_WAIT {
          self.start_probe_refill(core, now);
        }
      }
      HsPhase::ProbeBwRefill => {
        if !self.lt_is_locked && self.round_start {
          self.set_phase(core, HsPhase::ProbeBwUp);
          self.start_probe_up(core);
          self.cycle_stamp = now;
        }
      }
      HsPhase::ProbeBwUp => {
        self.probe_inflight_hi_upward(core, acked, app_limited);
        if app_limited {
          return;
        }
        let bw = self.effective_bw();
        if self.round_start && !bw_grew(self.full_bw, bw) && self.loss_delta_ppm >= 80_000 {
          self.start_probe_down(core, now);
          return;
        }
        let span = core.min_rtt().max(Duration::from_millis(1));
        let elapsed = now.saturating_duration_since(self.cycle_stamp);
        let pipe = mul_div(
          core.bdp_byte(bw),
          u64::from(core.tuning.up_gain_ppm),
          1_000_000,
        );
        let queue_full = elapsed >= span && core.inflight > pipe;
        let overdue = elapsed >= span.saturating_mul(UP_SPAN_MAX);
        if queue_full || overdue {
          self.start_probe_down(core, now);
        }
      }
      _ => {}
    }
  }

  pub(super) fn start_probe_up(&mut self, core: &CoreState) {
    self.full_bw = self.effective_bw();
    let quota = 1u64 << u32::from(self.probe_up_step.min(PROBE_UP_STEP_CAP));
    self.probe_up_cnt = (core.cwnd / quota).max(1);
    self.probe_up_byte = 0;
    self.probe_up_step = self.probe_up_step.saturating_add(1).min(PROBE_UP_STEP_CAP);
  }

  fn probe_inflight_hi_upward(&mut self, core: &CoreState, acked: u64, app_limited: bool) {
    if app_limited || core.cwnd < self.inflight_hi {
      return;
    }
    self.probe_up_byte = self.probe_up_byte.saturating_add(acked);
    if self.probe_up_byte >= self.probe_up_cnt.max(1) {
      let cnt = self.probe_up_cnt.max(1);
      let delta = self.probe_up_byte / cnt;
      self.probe_up_byte -= delta * cnt;
      let floor = core.cfg.min_cwnd.max(1);
      let max = core.cfg.max_cwnd.max(floor);
      self.inflight_hi = self
        .inflight_hi
        .saturating_add(delta.saturating_mul(MSS_BYTE))
        .min(max);
    }
    if self.round_start {
      self.start_probe_up(core);
    }
  }

  pub(super) fn check_probe_rtt(&mut self, core: &mut CoreState, now: Instant) {
    if self.phase == HsPhase::ProbeRtt {
      if self.probe_rtt_until.is_none_or(|until| now >= until) {
        let floor = core.cfg.min_cwnd.max(1);
        core.cwnd = self.prior_cwnd.max(floor);
        self.prior_cwnd = 0;
        self.probe_rtt_until = None;
        self.inflight_lo = u64::MAX;
        if self.full_bw == 0 {
          self.set_phase(core, HsPhase::Startup);
        } else {
          self.start_probe_down(core, now);
        }
      }
      return;
    }
    let due = now.saturating_duration_since(self.rtt_stamp) >= MIN_RTT_WINDOW;
    if due {
      self.prior_cwnd = core.cwnd;
      core.cwnd = core.cfg.min_cwnd.max(1);
      self.set_phase(core, HsPhase::ProbeRtt);
      self.probe_rtt_until = Some(deadline(now, PROBE_RTT_SPAN));
      self.update_pacing(core);
    }
  }

  pub(super) fn abort_probe_rtt(&mut self, core: &mut CoreState, now: Instant) {
    self.probe_rtt_until = None;
    self.prior_cwnd = 0;
    self.set_phase(core, HsPhase::ProbeBwDown);
    self.cycle_stamp = now;
    self.update_pacing(core);
  }
}
