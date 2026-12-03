use std::time::Duration;

use super::{
  HighspeedState, UNSET_MS, UNSET_U32, UNSET_US,
  filter::{
    BW_SAMPLE_MIN_CEIL_US, BW_SAMPLE_MIN_FLOOR_US, BW_SLOT_SPAN_MIN_US, BW_WIN, FULL_BW_STEP_MAX,
    HsPhase, IDLE_INTERVAL_US, LT_MIN_BYTE, PROBE_UP_STEP_CAP, RANDOM_LOSS_MAX_PPM,
    RANDOM_LOSS_QUEUE_MAX_US, RANDOM_LOSS_REPEAT_MAX, RANDOM_LOSS_SPIKE_DELTA_PPM,
    STARTUP_POLICER_LOSS_PPM, STARTUP_QUEUE_LOSS_PPM, STORM_LOSS_DELTA_PPM, UP_SPAN_MAX,
    VIVACE_QUEUE_FLOOR_US, bw_grew,
  },
  us_to_ms,
};
use crate::{
  AckSample, CongestionState, CoreState, MSS_BYTE, RateSample, byte_per_sec, micro, mul_div,
  mul_div_ppm,
};

const MIN_RTT_WINDOW_MS: u64 = 10_000;
const PROBE_RTT_SPAN_MS: u64 = 200;
/// Draft BBRv3 `PROBE_BW_MIN_WAIT_TIME_IN_MSEC`: lower bound of the randomized
/// ProbeBW DOWN/CRUISE span.
pub(super) const PROBE_WAIT_MIN_MS: u32 = 2_000;
/// Draft BBRv3 `PROBE_BW_MAX_WAIT_TIME_IN_MSEC`: upper bound of that span.
const PROBE_WAIT_MAX_MS: u32 = 3_000;

#[inline]
fn clamp_sub_rtt_bw(core: &CoreState, sample: &AckSample, estimate: u64, span_us: u64) -> u64 {
  let min_rtt = core.min_rtt();
  let min_rtt_us = micro(min_rtt);
  if min_rtt_us > 0 && span_us < min_rtt_us {
    let pipe_byte = core
      .cwnd
      .max(core.inflight.saturating_add(u64::from(sample.acked_byte)));
    let max_bw = mul_div(byte_per_sec(pipe_byte, min_rtt), 5, 4).max(1);
    estimate.min(max_bw)
  } else {
    estimate
  }
}

impl HighspeedState {
  pub(super) fn set_phase(&mut self, core: &mut CoreState, phase: HsPhase) {
    self.phase = phase;
    core.state = match phase {
      HsPhase::Startup => CongestionState::SlowStart,
      HsPhase::ProbeRtt => CongestionState::ProbeRtt,
      _ => CongestionState::ProbeBw,
    };
  }

  pub(super) fn advance_round(&mut self, core: &CoreState, now_ms: u64, rate: Option<RateSample>) {
    if let Some(rs) = rate
      && rs.valid
    {
      if !self.using_delivery_round {
        self.using_delivery_round = true;
        self.bw_win.set_window(BW_WIN as u64);
        self.bw_win.reset_time(u64::from(self.round_cnt));
      }
      if rs.prior_delivered >= self.next_round_delivered {
        self.next_round_delivered = rs.prior_delivered.saturating_add(rs.delivered);
        self.round_cnt = self.round_cnt.saturating_add(1);
        self.round_start = true;
      } else {
        self.round_start = false;
      }
    } else {
      let span_ms = us_to_ms(micro(core.srtt)).max(1);
      self.round_start = now_ms.saturating_sub(self.round_stamp_ms) >= span_ms;
      if self.round_start {
        self.round_stamp_ms = now_ms;
        self.round_cnt = self.round_cnt.saturating_add(1);
      }
    }
    if self.round_start {
      let cur_srtt_us = micro(core.srtt);
      let min_rtt_us = micro(core.min_rtt()).max(1);
      self.queue_grad_ppm = if self.prev_round_srtt_us > 0 {
        let cur = i64::try_from(cur_srtt_us).unwrap_or(i64::MAX);
        let prev = i64::from(self.prev_round_srtt_us);
        let diff = cur.saturating_sub(prev);
        let den = i64::try_from(min_rtt_us).unwrap_or(i64::MAX).max(1);
        let grad = diff.saturating_mul(1_000_000) / den;
        i32::try_from(grad.clamp(i64::from(i32::MIN), i64::from(i32::MAX))).unwrap_or(0)
      } else {
        0
      };
      self.loss_delta_ppm = (i64::from(core.loss_ppm) - i64::from(self.prev_round_loss_ppm)) as i32;
      let queue_free =
        micro(core.queue_delay()) < RANDOM_LOSS_QUEUE_MAX_US && self.queue_grad_ppm <= 0;
      let policer_safe = !self.lt_is_locked
        && now_ms >= self.lt_cooldown_until_ms
        && core.loss_ppm <= RANDOM_LOSS_MAX_PPM
        && self.loss_delta_ppm < RANDOM_LOSS_SPIKE_DELTA_PPM
        && u32::from(self.repeat_loss_cnt) < RANDOM_LOSS_REPEAT_MAX;
      self.random_loss_ppm = if queue_free && policer_safe {
        core.loss_ppm
      } else {
        0
      };
      self.prev_round_srtt_us = u32::try_from(cur_srtt_us).unwrap_or(u32::MAX - 1);
      self.prev_round_loss_ppm = core.loss_ppm;
    }
  }

  pub(super) fn record_bw(&mut self, core: &CoreState, estimate: u64, now_us: u64) {
    if self.using_delivery_round {
      self.bw_win.set_window(BW_WIN as u64);
      self.bw_win.update_max(u64::from(self.round_cnt), estimate);
      self.bw = self.bw_win.value();
    } else {
      let slot_span_us = micro(core.srtt).max(BW_SLOT_SPAN_MIN_US);
      self
        .bw_win
        .set_window((BW_WIN as u64).saturating_mul(slot_span_us.max(1)));
      self.bw = self.bw_win.update_max(now_us, estimate);
    }
  }

  #[inline]
  fn seed_initial_bw(
    &mut self,
    core: &CoreState,
    sample: &AckSample,
    deliv_us: u64,
    app_limited: bool,
  ) {
    if !app_limited && sample.acked_byte > 0 && !sample.rtt.is_zero() {
      let estimate = byte_per_sec(u64::from(sample.acked_byte), sample.rtt);
      if estimate > 0 {
        self.record_bw(core, estimate, deliv_us);
      }
    }
  }

  pub(super) fn update_bw(
    &mut self,
    core: &CoreState,
    sample: &AckSample,
    rate: Option<RateSample>,
    app_limited: bool,
  ) {
    let deliv_us = core.rel_us(sample.delivered_time);
    if let Some(rs) = rate
      && rs.valid
    {
      if rs.delivery_rate > 0 && (!rs.is_app_limited || rs.delivery_rate >= self.bw) {
        let estimate = clamp_sub_rtt_bw(core, sample, rs.delivery_rate, rs.interval_us);
        if estimate > 0 {
          self.record_bw(core, estimate, deliv_us);
        }
      } else if self.bw == 0 {
        self.seed_initial_bw(core, sample, deliv_us, app_limited);
      }
      return;
    }

    let min_span_us =
      (micro(core.min_rtt()) / 8).clamp(BW_SAMPLE_MIN_FLOOR_US, BW_SAMPLE_MIN_CEIL_US);
    if self.last_delivered_time_us == UNSET_US {
      self.last_delivered = sample.delivered;
      self.last_delivered_time_us = deliv_us;
      self.seed_initial_bw(core, sample, deliv_us, app_limited);
      return;
    }
    let interval_us = deliv_us.saturating_sub(self.last_delivered_time_us);
    if app_limited || interval_us > IDLE_INTERVAL_US {
      self.last_delivered = sample.delivered;
      self.last_delivered_time_us = deliv_us;
      if self.bw == 0 {
        self.seed_initial_bw(core, sample, deliv_us, app_limited);
      }
      return;
    }
    if interval_us < min_span_us {
      return;
    }
    let delivered = sample.delivered.saturating_sub(self.last_delivered);
    self.last_delivered = sample.delivered;
    self.last_delivered_time_us = deliv_us;
    if delivered > 0 {
      let raw = byte_per_sec(delivered, Duration::from_micros(interval_us));
      let estimate = clamp_sub_rtt_bw(core, sample, raw, interval_us);
      if estimate > 0 {
        self.record_bw(core, estimate, deliv_us);
      }
    }
  }

  pub(super) fn update_min_rtt(&mut self, core: &mut CoreState, now_ms: u64, rtt: Duration) {
    let rtt_us = u32::try_from(micro(rtt)).unwrap_or(u32::MAX - 1);
    let win_expired = now_ms.saturating_sub(self.rtt_win_stamp_ms) >= MIN_RTT_WINDOW_MS;
    if rtt_us > 0 && (self.rtt_win_us == UNSET_U32 || rtt_us < self.rtt_win_us || win_expired) {
      self.rtt_win_us = rtt_us;
      self.rtt_win_stamp_ms = now_ms;
    }
    if self.rtt_win_us == UNSET_U32 {
      return;
    }
    let stale = now_ms.saturating_sub(self.rtt_stamp_ms) >= MIN_RTT_WINDOW_MS;
    if core.min_rtt.is_none_or(|d| d.is_zero())
      || u64::from(self.rtt_win_us) <= micro(core.min_rtt())
      || stale
    {
      core.min_rtt = Some(Duration::from_micros(u64::from(self.rtt_win_us)));
      self.rtt_stamp_ms = self.rtt_win_stamp_ms;
    }
  }

  pub(super) fn update_extra(&mut self, core: &CoreState, sample: &AckSample, app_limited: bool) {
    if app_limited {
      self.extra.on_app_limited();
      return;
    }
    let now_us = core.rel_us(sample.now);
    self.extra.update(
      now_us,
      sample.acked_byte,
      self.effective_bw(),
      core.cwnd,
      u64::from(self.round_cnt),
    );
  }

  pub(super) fn check_startup(&mut self, core: &mut CoreState, now_ms: u64, app_limited: bool) {
    let bw = self.effective_bw();
    if self.phase != HsPhase::Startup || app_limited || bw == 0 || !self.round_start {
      return;
    }
    let (win_ppm, win_total) = core.round_loss();
    let min_rtt_us = micro(core.min_rtt());
    let q_delay_us = micro(core.queue_delay());
    let queue_buildup_loss = min_rtt_us > 0
      && q_delay_us >= VIVACE_QUEUE_FLOOR_US
      && q_delay_us > min_rtt_us / 2
      && win_ppm >= STARTUP_QUEUE_LOSS_PPM;
    let policer_cliff_loss = win_total >= LT_MIN_BYTE
      && win_ppm >= STARTUP_POLICER_LOSS_PPM
      && (self.loss_delta_ppm >= STORM_LOSS_DELTA_PPM || !bw_grew(self.full_bw, bw));
    if queue_buildup_loss || policer_cliff_loss {
      self.enter_drain(core, now_ms);
      return;
    }
    if bw_grew(self.full_bw, bw) {
      self.full_bw = bw;
      self.full_bw_step = 0;
      return;
    }
    self.full_bw_step = self.full_bw_step.saturating_add(1);
    if self.full_bw_step >= FULL_BW_STEP_MAX {
      self.enter_drain(core, now_ms);
    }
  }

  pub(super) fn check_drain(&mut self, core: &mut CoreState, now_ms: u64) {
    if self.phase != HsPhase::Drain {
      return;
    }
    let pipe = core
      .bdp_byte(self.effective_bw())
      .max(core.cfg.min_cwnd.max(1));
    if core.inflight <= pipe {
      if self.lt_is_locked {
        self.set_phase(core, HsPhase::ProbeBwCruise);
        self.cycle_stamp_ms = now_ms;
        self.arm_lt_settle(core, now_ms.saturating_mul(1_000));
      } else {
        self.start_probe_down(core, now_ms);
      }
    }
  }

  pub(super) fn start_probe_down(&mut self, core: &mut CoreState, now_ms: u64) {
    self.set_phase(core, HsPhase::ProbeBwDown);
    self.pick_probe_wait(core, now_ms);
    self.cycle_stamp_ms = now_ms;
  }

  /// Draft BBRv3 `pick_probe_wait`: the DOWN/CRUISE span is redrawn in
  /// `[2 s, 3 s)` each cycle. A fixed span phase-locks equal-RTT flows into the
  /// same probe cadence, so whichever wins the first shallow-buffer draining
  /// round keeps the lead; the jitter de-correlates them.
  fn pick_probe_wait(&mut self, core: &CoreState, now_ms: u64) {
    self.rng ^= (now_ms as u32)
      .rotate_left(13)
      .wrapping_add((core.inflight as u32).rotate_left(7))
      .wrapping_add(core.cwnd as u32)
      | 1;
    self.rng ^= self.rng << 13;
    self.rng ^= self.rng >> 17;
    self.rng ^= self.rng << 5;
    let span = PROBE_WAIT_MAX_MS - PROBE_WAIT_MIN_MS;
    self.probe_wait_ms = PROBE_WAIT_MIN_MS + self.rng % span;
  }

  fn start_probe_refill(&mut self, core: &mut CoreState, now_ms: u64) {
    self.inflight_lo = u64::MAX;
    self.set_phase(core, HsPhase::ProbeBwRefill);
    self.cycle_stamp_ms = now_ms;
  }

  pub(super) fn enter_drain(&mut self, core: &mut CoreState, now_ms: u64) {
    let floor = core.cfg.min_cwnd.max(1);
    let filled = core.cwnd.max(core.bdp_byte(self.effective_bw()));
    self.inflight_hi = self.inflight_hi.min(filled).max(floor);
    self.set_phase(core, HsPhase::Drain);
    self.cycle_stamp_ms = now_ms;
    self.update_pacing(core);
  }

  pub(super) fn update_probe_bw(
    &mut self,
    core: &mut CoreState,
    now_ms: u64,
    acked: u64,
    app_limited: bool,
  ) {
    match self.phase {
      HsPhase::ProbeBwDown => {
        if !self.lt_is_locked
          && now_ms.saturating_sub(self.cycle_stamp_ms) >= u64::from(self.probe_wait_ms)
        {
          self.start_probe_refill(core, now_ms);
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
        if !self.lt_is_locked
          && now_ms.saturating_sub(self.cycle_stamp_ms) >= u64::from(self.probe_wait_ms)
        {
          self.start_probe_refill(core, now_ms);
        }
      }
      HsPhase::ProbeBwRefill => {
        if !self.lt_is_locked && self.round_start {
          self.set_phase(core, HsPhase::ProbeBwUp);
          // Each ProbeBw cycle starts its ramp from the slowest step; the step
          // may only advance inside this cycle, not accumulate for days.
          self.probe_up_step = 0;
          self.start_probe_up(core);
          self.cycle_stamp_ms = now_ms;
        }
      }
      HsPhase::ProbeBwUp => {
        self.probe_inflight_hi_upward(core, acked, app_limited);
        if app_limited {
          return;
        }
        let bw = self.effective_bw();
        if self.round_start
          && !bw_grew(self.full_bw, bw)
          && self.loss_delta_ppm >= RANDOM_LOSS_SPIKE_DELTA_PPM
        {
          self.start_probe_down(core, now_ms);
          return;
        }
        let span_ms = us_to_ms(micro(core.min_rtt())).max(1);
        let elapsed_ms = now_ms.saturating_sub(self.cycle_stamp_ms);
        let pipe = mul_div_ppm(core.bdp_byte(bw), u64::from(core.tuning.up_gain_ppm));
        let queue_full = elapsed_ms >= span_ms && core.inflight > pipe;
        let overdue = elapsed_ms >= span_ms.saturating_mul(UP_SPAN_MAX);
        if queue_full || overdue {
          self.start_probe_down(core, now_ms);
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
      // `probe_up_byte` is bytes while `cnt` can collapse to 1, so an
      // unclamped delta would add ~ACK-size * MSS and erase the learned
      // upper bound. Grow by at most one MSS and consume the budget.
      let delta = (self.probe_up_byte / cnt).min(1);
      self.probe_up_byte = 0;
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

  pub(super) fn check_probe_rtt(&mut self, core: &mut CoreState, now_ms: u64) {
    if self.phase == HsPhase::ProbeRtt {
      if self.probe_rtt_until_ms == UNSET_MS || now_ms >= self.probe_rtt_until_ms {
        let floor = core.cfg.min_cwnd.max(1);
        core.cwnd = self.prior_cwnd.max(floor);
        self.prior_cwnd = 0;
        self.probe_rtt_until_ms = UNSET_MS;
        self.inflight_lo = u64::MAX;
        if self.full_bw == 0 {
          self.set_phase(core, HsPhase::Startup);
        } else {
          self.start_probe_down(core, now_ms);
        }
      }
      return;
    }
    let due = now_ms.saturating_sub(self.rtt_stamp_ms) >= MIN_RTT_WINDOW_MS;
    if due {
      self.prior_cwnd = core.cwnd;
      core.cwnd = core.cfg.min_cwnd.max(1);
      self.set_phase(core, HsPhase::ProbeRtt);
      self.probe_rtt_until_ms = now_ms.saturating_add(PROBE_RTT_SPAN_MS);
      self.update_pacing(core);
    }
  }

  pub(super) fn abort_probe_rtt(&mut self, core: &mut CoreState, now_ms: u64) {
    self.probe_rtt_until_ms = UNSET_MS;
    self.prior_cwnd = 0;
    self.set_phase(core, HsPhase::ProbeBwDown);
    self.cycle_stamp_ms = now_ms;
    self.update_pacing(core);
  }
}
