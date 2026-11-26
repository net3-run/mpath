use std::time::{Duration, Instant};

use mpath_cc::{AckSample, CongestionState, MSS_BYTE, byte_per_sec, deadline, micro, mul_div};

use super::{
  Highspeed,
  filter::{
    BW_SAMPLE_MIN_CEIL, BW_SAMPLE_MIN_FLOOR, BW_SLOT_SPAN_MIN, FULL_BW_STEP_MAX, HsPhase,
    IDLE_INTERVAL, LT_SETTLE_FLOOR, MIN_RTT_WINDOW, PROBE_RTT_SPAN, PROBE_UP_STEP_CAP, PROBE_WAIT,
    STARTUP_QUEUE_LOSS_PPM, UP_SPAN_MAX, VIVACE_QUEUE_FLOOR, bw_grew,
  },
};

impl Highspeed {
  /// Map an internal phase onto the public state machine.
  pub(super) fn set_phase(&mut self, phase: HsPhase) {
    self.phase = phase;
    self.core.state = match phase {
      HsPhase::Startup => CongestionState::SlowStart,
      HsPhase::ProbeRtt => CongestionState::ProbeRtt,
      _ => CongestionState::ProbeBw,
    };
  }

  /// Packet-timed round tracking: a round ends once a smoothed RTT elapsed,
  /// updating inter-round delay gradient and loss slope.
  pub(super) fn advance_round(&mut self, now: Instant) {
    let span = self.core.srtt.max(Duration::from_millis(1));
    self.round_start = now.saturating_duration_since(self.round_stamp) >= span;
    if self.round_start {
      self.round_stamp = now;
      let cur_srtt_us = micro(self.core.srtt);
      let min_rtt_us = micro(self.core.min_rtt()).max(1);
      self.queue_grad_ppm = if self.prev_round_srtt_us > 0 {
        let diff = i128::from(cur_srtt_us) - i128::from(self.prev_round_srtt_us);
        let grad = (diff * 1_000_000) / i128::from(min_rtt_us);
        i32::try_from(grad.clamp(i128::from(i32::MIN), i128::from(i32::MAX))).unwrap_or(0)
      } else {
        0
      };
      self.loss_delta_ppm =
        (i64::from(self.core.loss_ppm) - i64::from(self.prev_round_loss_ppm)) as i32;
      self.prev_round_srtt_us = cur_srtt_us;
      self.prev_round_loss_ppm = self.core.loss_ppm;
    }
  }

  fn record_bw(&mut self, estimate: u64, now: Instant) {
    let slot_span = self.core.srtt.max(BW_SLOT_SPAN_MIN);
    self.bw = self.bw_win.record(estimate, slot_span, now);
  }

  /// Rate sample. App-limited or idle gaps never enter the max filter, and
  /// sub-`min_span` ACK bursts are accumulated before dividing by elapsed time.
  pub(super) fn update_bw(&mut self, sample: &AckSample, app_limited: bool) {
    let min_span = (self.core.min_rtt() / 8).clamp(BW_SAMPLE_MIN_FLOOR, BW_SAMPLE_MIN_CEIL);
    let Some(prev_at) = self.last_delivered_time else {
      self.last_delivered = sample.delivered;
      self.last_delivered_time = Some(sample.delivered_time);
      if !app_limited && sample.acked_byte > 0 && !sample.rtt.is_zero() {
        let estimate = byte_per_sec(u64::from(sample.acked_byte), sample.rtt);
        if estimate > 0 {
          self.record_bw(estimate, sample.delivered_time);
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
          self.record_bw(estimate, sample.delivered_time);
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
      let min_rtt = self.core.min_rtt();
      if !min_rtt.is_zero() && interval < min_rtt {
        let pipe_byte = self.core.cwnd.max(
          self
            .core
            .inflight
            .saturating_add(u64::from(sample.acked_byte)),
        );
        let max_bw = mul_div(byte_per_sec(pipe_byte, min_rtt), 5, 4).max(1);
        estimate = estimate.min(max_bw);
      }
      if estimate > 0 {
        self.record_bw(estimate, sample.delivered_time);
      }
    }
  }

  /// 10s minimum RTT window. A stale window may adopt a higher floor.
  pub(super) fn update_min_rtt(&mut self, now: Instant, rtt: Duration) {
    let win_expired = now.saturating_duration_since(self.rtt_win_stamp) >= MIN_RTT_WINDOW;
    if !rtt.is_zero() && (rtt < self.rtt_win || win_expired) {
      self.rtt_win = rtt;
      self.rtt_win_stamp = now;
    }
    if self.rtt_win == Duration::MAX {
      return;
    }
    let stale = now.saturating_duration_since(self.rtt_stamp) >= MIN_RTT_WINDOW;
    if self.rtt_win <= self.core.min_rtt() || stale {
      self.core.min_rtt = Some(self.rtt_win);
      self.rtt_stamp = self.rtt_win_stamp;
    }
  }

  pub(super) fn update_extra(&mut self, sample: &AckSample, app_limited: bool) {
    self.extra.update(
      sample.now,
      sample.acked_byte,
      self.effective_bw(),
      self.core.cwnd,
      self.round_start,
      app_limited,
    );
  }

  /// Startup exit: bandwidth stalled for `FULL_BW_STEP_MAX` rounds or real
  /// queueing buildup with loss.
  pub(super) fn check_startup(&mut self, now: Instant, app_limited: bool) {
    let bw = self.effective_bw();
    if self.phase != HsPhase::Startup || app_limited || bw == 0 || !self.round_start {
      return;
    }
    let (win_ppm, _) = self.core.round_loss();
    let min_rtt = self.core.min_rtt();
    let q_delay = self.core.queue_delay();
    let queue_buildup_loss = !min_rtt.is_zero()
      && q_delay >= VIVACE_QUEUE_FLOOR
      && q_delay > min_rtt / 2
      && win_ppm >= STARTUP_QUEUE_LOSS_PPM;
    if queue_buildup_loss {
      self.enter_drain(now);
      return;
    }
    if bw_grew(self.full_bw, bw) {
      self.full_bw = bw;
      self.full_bw_step = 0;
      return;
    }
    self.full_bw_step = self.full_bw_step.saturating_add(1);
    if self.full_bw_step >= FULL_BW_STEP_MAX {
      self.enter_drain(now);
    }
  }

  /// Drain: pace at half rate until the flight fits the pipe again.
  pub(super) fn check_drain(&mut self, now: Instant) {
    if self.phase != HsPhase::Drain {
      return;
    }
    let pipe = self
      .core
      .bdp_byte(self.effective_bw())
      .max(self.core.cfg.min_cwnd.max(1));
    if self.core.inflight <= pipe {
      if self.lt_is_locked {
        self.set_phase(HsPhase::ProbeBwCruise);
        self.cycle_stamp = now;
        let settle = self.core.srtt.saturating_mul(2).max(LT_SETTLE_FLOOR);
        self.lt_settle_until = deadline(now, settle);
        self.lt_verify_stamp = now;
        self.lt_lock_acked = 0;
        self.lt_lock_lost = 0;
      } else {
        self.start_probe_down(now);
      }
    }
  }

  pub(super) fn start_probe_down(&mut self, now: Instant) {
    self.set_phase(HsPhase::ProbeBwDown);
    self.cycle_stamp = now;
  }

  fn start_probe_refill(&mut self, now: Instant) {
    self.inflight_lo = u64::MAX;
    self.set_phase(HsPhase::ProbeBwRefill);
    self.cycle_stamp = now;
  }

  /// Record the level that filled the pipe as the long-term ceiling, then
  /// pace at half rate until the queue built during Startup is drained.
  pub(super) fn enter_drain(&mut self, now: Instant) {
    let floor = self.core.cfg.min_cwnd.max(1);
    let filled = self.core.cwnd.max(self.core.bdp_byte(self.effective_bw()));
    self.inflight_hi = self.inflight_hi.min(filled).max(floor);
    self.set_phase(HsPhase::Drain);
    self.cycle_stamp = now;
    self.update_pacing();
  }

  /// ProbeBW cycle: Down -> Cruise -> Refill -> Up -> Down.
  pub(super) fn update_probe_bw(&mut self, now: Instant, acked: u64, app_limited: bool) {
    match self.phase {
      HsPhase::ProbeBwDown => {
        if !self.lt_is_locked && now.saturating_duration_since(self.cycle_stamp) >= PROBE_WAIT {
          self.start_probe_refill(now);
        } else {
          let pipe = self
            .core
            .bdp_byte(self.effective_bw())
            .max(self.core.cfg.min_cwnd.max(1));
          if self.core.inflight <= pipe && self.core.cwnd <= self.inflight_with_headroom() {
            self.set_phase(HsPhase::ProbeBwCruise);
          }
        }
      }
      HsPhase::ProbeBwCruise => {
        if !self.lt_is_locked && now.saturating_duration_since(self.cycle_stamp) >= PROBE_WAIT {
          self.start_probe_refill(now);
        }
      }
      HsPhase::ProbeBwRefill => {
        if !self.lt_is_locked && self.round_start {
          self.set_phase(HsPhase::ProbeBwUp);
          self.start_probe_up();
          self.cycle_stamp = now;
        }
      }
      HsPhase::ProbeBwUp => {
        self.probe_inflight_hi_upward(acked, app_limited);
        if app_limited {
          return;
        }
        let bw = self.effective_bw();
        if self.round_start && !bw_grew(self.full_bw, bw) && self.loss_delta_ppm >= 80_000 {
          self.start_probe_down(now);
          return;
        }
        let span = self.core.min_rtt().max(Duration::from_millis(1));
        let elapsed = now.saturating_duration_since(self.cycle_stamp);
        let pipe = mul_div(
          self.core.bdp_byte(bw),
          u64::from(self.core.tuning.up_gain_ppm),
          1_000_000,
        );
        let queue_full = elapsed >= span && self.core.inflight > pipe;
        let overdue = elapsed >= span.saturating_mul(UP_SPAN_MAX);
        if queue_full || overdue {
          self.start_probe_down(now);
        }
      }
      _ => {}
    }
  }

  /// Arm the BBRv3 inflight_hi slope: one MSS raise per `probe_up_cnt` acked
  /// bytes, with the quota halving every round so probing accelerates while
  /// the window itself stays the limiting factor.
  fn start_probe_up(&mut self) {
    self.full_bw = self.effective_bw();
    let quota = 1u64 << u32::from(self.probe_up_step.min(PROBE_UP_STEP_CAP));
    self.probe_up_cnt = (self.core.cwnd / quota).max(1);
    self.probe_up_byte = 0;
    self.probe_up_step = self.probe_up_step.saturating_add(1).min(PROBE_UP_STEP_CAP);
  }

  /// Grow the long-term ceiling while the window itself is the limiting
  /// factor; `u64::MAX` means the pipe was never bounded, so nothing to raise.
  fn probe_inflight_hi_upward(&mut self, acked: u64, app_limited: bool) {
    if app_limited || self.core.cwnd < self.inflight_hi {
      return;
    }
    self.probe_up_byte = self.probe_up_byte.saturating_add(acked);
    if self.probe_up_byte >= self.probe_up_cnt.max(1) {
      let cnt = self.probe_up_cnt.max(1);
      let delta = self.probe_up_byte / cnt;
      self.probe_up_byte -= delta * cnt;
      let floor = self.core.cfg.min_cwnd.max(1);
      let max = self.core.cfg.max_cwnd.max(floor);
      self.inflight_hi = self
        .inflight_hi
        .saturating_add(delta.saturating_mul(MSS_BYTE))
        .min(max);
    }
    if self.round_start {
      self.start_probe_up();
    }
  }

  /// ProbeRtt: periodically drain to the floor window and refresh `min_rtt`.
  pub(super) fn check_probe_rtt(&mut self, now: Instant) {
    if self.phase == HsPhase::ProbeRtt {
      if self.probe_rtt_until.is_none_or(|until| now >= until) {
        let floor = self.core.cfg.min_cwnd.max(1);
        self.core.cwnd = self.prior_cwnd.max(floor);
        self.prior_cwnd = 0;
        self.probe_rtt_until = None;
        self.inflight_lo = u64::MAX;
        if self.full_bw == 0 {
          self.set_phase(HsPhase::Startup);
        } else {
          self.start_probe_down(now);
        }
      }
      return;
    }
    let due = now.saturating_duration_since(self.rtt_stamp) >= MIN_RTT_WINDOW;
    if due {
      self.prior_cwnd = self.core.cwnd;
      self.core.cwnd = self.core.cfg.min_cwnd.max(1);
      self.set_phase(HsPhase::ProbeRtt);
      self.probe_rtt_until = Some(deadline(now, PROBE_RTT_SPAN));
      self.update_pacing();
    }
  }

  pub(super) fn abort_probe_rtt(&mut self, now: Instant) {
    self.probe_rtt_until = None;
    self.prior_cwnd = 0;
    self.set_phase(HsPhase::ProbeBwDown);
    self.cycle_stamp = now;
    self.update_pacing();
  }
}
