use std::time::{Duration, Instant};

use aok::{OK, Void};
use mpath_cc::{
  AckSample, Congestion, CongestionConfig, CongestionMode, CongestionState, CoreState,
  HighspeedTuning, LossSample,
};
use mpath_codec::{Decode, Encode, Reader, Writer};

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

#[test]
fn core_state_tracks_loss_ratio_and_pacing() -> Void {
  let t0 = Instant::now();
  let mut core = CoreState::new(CongestionConfig::default(), t0, CongestionState::SlowStart);

  // Feed two delivery intervals cleanly and verify RTT + PTO updates.
  for step in 1..=8u64 {
    let now = t0 + Duration::from_millis(step * 40);
    core.note_ack(&AckSample {
      now,
      pkt_num: step,
      acked_byte: 1_200,
      rtt: Duration::from_millis(40),
      ack_delay: Duration::ZERO,
      delivered: step * 1_200,
      delivered_time: now,
    });
  }
  assert!(core.pto() >= Duration::from_millis(40));
  assert_eq!(core.min_rtt(), Duration::from_millis(40));

  let loss_t = t0 + Duration::from_millis(400);
  core.note_loss(&LossSample {
    now: loss_t,
    pkt_num: 9,
    lost_byte: 1_200,
    persistent: false,
  });
  assert!(core.loss_ppm > 0);

  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    CongestionMode::Smooth.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(CongestionMode::decode(&mut r)?, CongestionMode::Smooth);
  OK
}

#[test]
fn queue_delay_does_not_double_subtract_ack_delay() -> Void {
  let t0 = Instant::now();
  let mut core = CoreState::new(CongestionConfig::default(), t0, CongestionState::SlowStart);
  core.note_ack(&AckSample {
    now: t0 + Duration::from_millis(40),
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(40),
    ack_delay: Duration::from_millis(4),
    delivered: 1_200,
    delivered_time: t0,
  });
  core.note_ack(&AckSample {
    now: t0 + Duration::from_millis(100),
    pkt_num: 2,
    acked_byte: 1_200,
    rtt: Duration::from_millis(60),
    ack_delay: Duration::from_millis(4),
    delivered: 2_400,
    delivered_time: t0,
  });
  assert_eq!(
    core.queue_delay(),
    core.rtt_prop(),
    "rtt samples already exclude ACK dwell; queue_delay must not subtract it again"
  );
  assert!(
    core.queue_delay() > Duration::from_millis(1),
    "a 20ms RTT increase must survive delayed-ACK subtraction, got {:?}",
    core.queue_delay()
  );
  OK
}

#[test]
fn fixed_sentinel_rate_does_not_poison_highspeed_switch() -> Void {
  let t0 = Instant::now();
  let cfg = CongestionConfig {
    pacing_gain_ppm: u32::MAX,
    burst_byte_max: u32::MAX,
    ..Default::default()
  };
  let mut cc = Congestion::new(CongestionMode::Fixed, cfg, t0);
  for step in 1..=8u64 {
    let now = t0 + Duration::from_millis(step * 40);
    cc.on_ack(AckSample {
      now,
      pkt_num: step,
      acked_byte: 1_200,
      rtt: Duration::from_millis(40),
      ack_delay: Duration::ZERO,
      delivered: step * 1_200,
      delivered_time: now,
    });
  }
  cc.switch_mode(CongestionMode::Highspeed, t0 + Duration::from_millis(360));
  for step in 9..=12u64 {
    let now = t0 + Duration::from_millis(step * 40);
    cc.on_ack(AckSample {
      now,
      pkt_num: step,
      acked_byte: 1_200,
      rtt: Duration::from_millis(40),
      ack_delay: Duration::ZERO,
      delivered: step * 1_200,
      delivered_time: now,
    });
  }
  assert!(
    cc.pacing_rate() < u64::from(u32::MAX),
    "Fixed sentinel pacing must be clamped before seeding Highspeed, got {}",
    cc.pacing_rate()
  );
  OK
}

#[test]
fn decoded_zero_bounds_are_sanitized() -> Void {
  let bad = CongestionConfig {
    initial_cwnd: 0,
    min_cwnd: 0,
    max_cwnd: 0,
    pacing_gain_ppm: 1_000_000,
    burst_byte_max: 0,
    target_queue_delay: Duration::ZERO,
    tuning: HighspeedTuning::default(),
  };
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    bad.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let decoded = CongestionConfig::decode(&mut r)?;
  assert!(decoded.min_cwnd >= 1);
  assert!(decoded.initial_cwnd >= decoded.min_cwnd);
  assert!(decoded.burst_byte_max >= 1);

  let t0 = Instant::now();
  let cc = Congestion::new(CongestionMode::Highspeed, decoded, t0);
  let decision = cc.decision(t0);
  assert!(decision.can_send);
  assert!(decision.burst_byte_max >= 1);
  OK
}

#[test]
fn smooth_zero_owd_does_not_pin_highspeed_min_rtt_to_zero() -> Void {
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Smooth, CongestionConfig::default(), t0);
  let rtt = Duration::from_millis(30);
  cc.on_ack_with(
    AckSample {
      now: t0 + rtt,
      pkt_num: 1,
      acked_byte: 1_200,
      rtt,
      ack_delay: Duration::ZERO,
      delivered: 1_200,
      delivered_time: t0 + rtt,
    },
    Some(Duration::ZERO),
    false,
  );
  assert_eq!(cc.min_rtt(), Duration::ZERO);

  let switch_at = t0 + Duration::from_millis(40);
  cc.switch_mode(CongestionMode::Highspeed, switch_at);
  let ack_at = switch_at + rtt;
  cc.on_ack(AckSample {
    now: ack_at,
    pkt_num: 2,
    acked_byte: 1_200,
    rtt,
    ack_delay: Duration::ZERO,
    delivered: 2_400,
    delivered_time: ack_at,
  });
  assert_eq!(cc.min_rtt(), rtt);
  OK
}

#[test]
fn decision_zero_burst_with_cwnd_room_always_returns_positive_delay() -> Void {
  let t0 = Instant::now();
  let cfg = CongestionConfig {
    initial_cwnd: 2_401,
    min_cwnd: 1_200,
    max_cwnd: 1_000_000,
    ..Default::default()
  };

  // Case 1: rate >= 2 GB/s where `byte_to_ns(1) == 0` at `now_ns == next_send_ns`.
  let mut fast = CoreState::new(cfg, t0, CongestionState::ProbeBw);
  fast.set_pacing_rate(2_000_000_000);
  fast.restart_pacing(t0);
  fast.on_overhead_at(fast.bucket_cap(), t0);
  fast.inflight = 2_400;
  let d1 = fast.decision(t0);
  assert!(d1.can_send);
  assert_eq!(d1.burst_byte_max, 0);
  assert!(
    d1.pacing_delay > Duration::ZERO,
    "expected positive pacing_delay when burst is 0 and cwnd has room"
  );
  assert!(fast.decision(t0 + d1.pacing_delay).burst_byte_max >= 1);

  // Case 2: non-divisor rate where `mul_div_ns(rate, byte_to_ns(1)) == 0`.
  let mut odd = CoreState::new(cfg, t0, CongestionState::ProbeBw);
  odd.set_pacing_rate(3_333_333);
  odd.restart_pacing(t0);
  odd.on_overhead_at(odd.bucket_cap(), t0);
  odd.inflight = 2_400;
  let probe_at = t0 + Duration::from_nanos(300);
  let d2 = odd.decision(probe_at);
  assert!(d2.can_send);
  assert_eq!(d2.burst_byte_max, 0);
  assert!(
    d2.pacing_delay > Duration::ZERO,
    "expected positive pacing_delay at sub-byte boundary"
  );
  assert!(odd.decision(probe_at + d2.pacing_delay).burst_byte_max >= 1);
  OK
}

#[test]
fn core_state_sanitizes_caller_tuning_bounds() -> Void {
  let t0 = Instant::now();
  let bad = HighspeedTuning {
    loss_thresh_ppm: 0,
    beta_ppm: 0,
    loss_round_streak_min: 0,
    startup_gain_ppm: 0,
    up_gain_ppm: 0,
    down_gain_ppm: 0,
    cwnd_gain_ppm: 0,
    headroom_ppm: 0,
  };
  let cfg = CongestionConfig {
    tuning: bad,
    ..Default::default()
  };
  let core = CoreState::new(cfg, t0, CongestionState::SlowStart);
  assert_eq!(core.tuning, bad.sanitized());
  assert_eq!(core.cfg.tuning, bad.sanitized());
  OK
}
