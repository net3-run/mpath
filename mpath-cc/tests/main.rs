use std::{
  fmt::Debug,
  time::{Duration, Instant},
};

use aok::{OK, Void};
use mpath_cc::{
  AckSample, Congestion, CongestionConfig, CongestionMode, CongestionSnapshot, CongestionState,
  HighspeedTuning, LossSample, mul_div, mul_div_ppm,
};
use mpath_codec::{Decode, Encode, Reader, Writer};

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

fn ack_of(
  now: Instant,
  pkt_num: u64,
  rtt: Duration,
  ack_delay: Duration,
  delivered: u64,
  acked_byte: u32,
) -> AckSample {
  AckSample {
    now,
    pkt_num,
    acked_byte,
    rtt,
    ack_delay,
    delivered,
    delivered_time: now,
  }
}

fn ack(
  now: Instant,
  pkt_num: u64,
  rtt: Duration,
  ack_delay: Duration,
  delivered: u64,
) -> AckSample {
  ack_of(now, pkt_num, rtt, ack_delay, delivered, 1_200)
}

fn feed_ack(cc: &mut Congestion, now: Instant, pkt_num: u64, rtt: Duration, delivered: u64) {
  cc.on_ack(ack(now, pkt_num, rtt, Duration::ZERO, delivered));
}

fn roundtrip<T>(value: T) -> Void
where
  T: Encode + for<'de> Decode<'de> + PartialEq + Debug,
{
  let mut buf = [0u8; 256];
  let mut w = Writer::new(&mut buf);
  value.encode(&mut w)?;
  let wire = w.finish().to_vec();
  let mut r = Reader::new(&wire);
  let decoded = T::decode(&mut r)?;
  assert_eq!(decoded, value);
  OK
}

#[test]
fn highspeed_grows_and_paces() -> Void {
  let cfg = CongestionConfig::default();
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, t0);
  for step in 1..=20u64 {
    let now = t0 + Duration::from_millis(step * 20);
    feed_ack(&mut cc, now, step, Duration::from_millis(20), step * 1_200);
  }
  let snap = cc.snapshot();
  assert_eq!(snap.mode, CongestionMode::Highspeed);
  assert!(snap.cwnd >= cfg.initial_cwnd);
  assert!(snap.pacing_rate > 0);
  assert_eq!(snap.min_rtt, Duration::from_millis(20));
  let decision = cc.decision(t0 + Duration::from_millis(400));
  assert!(decision.can_send);
  assert!(decision.burst_byte_max <= cfg.burst_byte_max);
  assert!(decision.burst_byte_max <= u32::try_from(decision.cwnd)?);
  assert!(cc.pto() > cc.srtt());
  OK
}

#[test]
fn highspeed_loss_cancels_probe_rtt_restore() -> Void {
  let cfg = CongestionConfig::default();
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, t0);
  feed_ack(
    &mut cc,
    t0 + Duration::from_secs(1),
    1,
    Duration::from_millis(20),
    1_200,
  );
  let prior = cc.cwnd();

  // A stale RTT minimum enters ProbeRtt and shrinks the window to the floor.
  feed_ack(
    &mut cc,
    t0 + Duration::from_secs(12),
    2,
    Duration::from_millis(20),
    2_400,
  );
  assert_eq!(cc.state(), CongestionState::ProbeRtt);
  assert!(cc.cwnd() < prior);

  cc.on_loss(LossSample {
    now: t0 + Duration::from_secs(12) + Duration::from_millis(1),
    pkt_num: 3,
    lost_byte: 1_200,
    persistent: false,
  });
  assert_ne!(cc.state(), CongestionState::ProbeRtt);

  // Passing the probe deadline must not restore the pre-probe window.
  feed_ack(
    &mut cc,
    t0 + Duration::from_secs(12) + Duration::from_millis(300),
    4,
    Duration::from_millis(20),
    3_600,
  );
  assert!(cc.cwnd() < prior);
  assert_ne!(cc.state(), CongestionState::ProbeRtt);
  OK
}

#[test]
fn balanced_slow_start_halves_on_loss_and_recovers() -> Void {
  let cfg = CongestionConfig::default();
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Balanced, cfg, t0);
  for step in 1..=10u64 {
    let now = t0 + Duration::from_millis(step * 30);
    feed_ack(&mut cc, now, step, Duration::from_millis(30), step * 1_200);
  }
  let grown = cc.cwnd();
  assert!(grown > cfg.initial_cwnd);

  let loss_at = t0 + Duration::from_millis(500);
  cc.on_loss(LossSample {
    now: loss_at,
    pkt_num: 11,
    lost_byte: 1_200,
    persistent: false,
  });
  let reduced = cc.cwnd();
  assert!(reduced < grown);
  assert!(reduced >= cfg.min_cwnd);
  assert_eq!(cc.state(), CongestionState::Recovery);

  let later = loss_at + Duration::from_millis(120);
  feed_ack(&mut cc, later, 12, Duration::from_millis(30), 13 * 1_200);
  assert_eq!(cc.state(), CongestionState::CongestionAvoidance);
  assert!(cc.cwnd() >= cfg.min_cwnd);
  OK
}

#[test]
fn smooth_yields_when_queue_delay_rises() -> Void {
  let cfg = CongestionConfig::default();
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Smooth, cfg, t0);
  for step in 1..=5u64 {
    let now = t0 + Duration::from_millis(step * 20);
    feed_ack(&mut cc, now, step, Duration::from_millis(20), step * 1_200);
  }
  let calm = cc.cwnd();
  assert!(calm > cfg.initial_cwnd);
  assert_eq!(cc.min_rtt(), Duration::from_millis(20));

  for step in 6..=12u64 {
    let now = t0 + Duration::from_millis(step * 20);
    cc.on_ack(ack(
      now,
      step,
      Duration::from_millis(120),
      Duration::from_millis(10),
      step * 1_200,
    ));
  }
  assert!(cc.cwnd() < calm);
  assert!(cc.snapshot().queue_delay > cfg.target_queue_delay);
  OK
}

#[test]
fn smooth_refreshes_stale_base_rtt() -> Void {
  let cfg = CongestionConfig::default();
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Smooth, cfg, t0);
  feed_ack(
    &mut cc,
    t0 + Duration::from_secs(1),
    1,
    Duration::from_millis(20),
    1_200,
  );
  feed_ack(
    &mut cc,
    t0 + Duration::from_secs(61),
    2,
    Duration::from_millis(100),
    2_400,
  );
  feed_ack(
    &mut cc,
    t0 + Duration::from_secs(62),
    3,
    Duration::from_millis(100),
    3_600,
  );
  assert_eq!(cc.min_rtt(), Duration::from_millis(20));
  feed_ack(
    &mut cc,
    t0 + Duration::from_secs(122),
    4,
    Duration::from_millis(100),
    4_800,
  );
  assert_eq!(cc.min_rtt(), Duration::from_millis(100));
  OK
}

#[test]
fn smooth_probe_restores_window() -> Void {
  let cfg = CongestionConfig::default();
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Smooth, cfg, t0);
  feed_ack(
    &mut cc,
    t0 + Duration::from_secs(1),
    1,
    Duration::from_millis(20),
    1_200,
  );
  let prior = cc.cwnd();
  feed_ack(
    &mut cc,
    t0 + Duration::from_secs(61),
    2,
    Duration::from_millis(100),
    2_400,
  );
  assert!(cc.cwnd() < prior);
  feed_ack(
    &mut cc,
    t0 + Duration::from_secs(61) + Duration::from_millis(300),
    3,
    Duration::from_millis(20),
    3_600,
  );
  assert!(cc.cwnd() > prior);
  OK
}

#[test]
fn smooth_loss_cancels_probe_restore() -> Void {
  let cfg = CongestionConfig::default();
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Smooth, cfg, t0);
  feed_ack(
    &mut cc,
    t0 + Duration::from_secs(1),
    1,
    Duration::from_millis(20),
    1_200,
  );
  let prior = cc.cwnd();

  // The base window expires and starts the RTT probe, shrinking the window.
  feed_ack(
    &mut cc,
    t0 + Duration::from_secs(61),
    2,
    Duration::from_millis(100),
    2_400,
  );
  let probing = cc.cwnd();
  assert!(probing < prior);

  cc.on_loss(LossSample {
    now: t0 + Duration::from_secs(61) + Duration::from_millis(1),
    pkt_num: 3,
    lost_byte: 1_200,
    persistent: false,
  });
  let after_loss = cc.cwnd();
  assert!(after_loss <= probing);

  // Passing the probe deadline must not restore the pre-probe window.
  feed_ack(
    &mut cc,
    t0 + Duration::from_secs(61) + Duration::from_millis(300),
    4,
    Duration::from_millis(20),
    3_600,
  );
  assert!(cc.cwnd() < prior);
  OK
}

#[test]
fn fixed_is_deterministic() -> Void {
  let cfg = CongestionConfig {
    pacing_gain_ppm: 500_000,
    ..CongestionConfig::default()
  };
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Fixed, cfg, t0);
  assert_eq!(cc.cwnd(), cfg.initial_cwnd);
  assert_eq!(cc.pacing_rate(), 500_000);
  for step in 1..=8u64 {
    let now = t0 + Duration::from_millis(step * 10);
    feed_ack(&mut cc, now, step, Duration::from_millis(10), step * 1_200);
    assert_eq!(cc.cwnd(), cfg.initial_cwnd);
    assert_eq!(cc.pacing_rate(), 500_000);
  }
  cc.on_loss(LossSample {
    now: t0 + Duration::from_millis(100),
    pkt_num: 9,
    lost_byte: 1_200,
    persistent: true,
  });
  assert_eq!(cc.cwnd(), cfg.initial_cwnd);
  assert_eq!(cc.state(), CongestionState::Fixed);
  cc.on_sent(4_000);
  cc.on_timeout(t0 + Duration::from_millis(200));
  assert_eq!(cc.inflight(), 0);
  assert_eq!(cc.cwnd(), cfg.initial_cwnd);
  OK
}

#[test]
fn switch_mode_keeps_continuous_state() -> Void {
  let cfg = CongestionConfig::default();
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, t0);
  for step in 1..=8u64 {
    let now = t0 + Duration::from_millis(step * 25);
    feed_ack(&mut cc, now, step, Duration::from_millis(25), step * 1_200);
  }
  cc.on_sent(3_000);
  let before = cc.snapshot();
  assert!(before.inflight > 0);

  let mut expect_from = before.mode;
  for mode in [
    CongestionMode::Smooth,
    CongestionMode::Balanced,
    CongestionMode::Fixed,
    CongestionMode::Highspeed,
  ] {
    let event = cc.switch_mode(mode, t0 + Duration::from_secs(1));
    assert_eq!(event.from, expect_from);
    assert_eq!(event.to, mode);
    expect_from = mode;
    let after = cc.snapshot();
    assert_eq!(after.mode, mode);
    assert_eq!(after.cwnd, before.cwnd);
    assert_eq!(after.ssthresh, before.ssthresh);
    assert_eq!(after.srtt, before.srtt);
    assert_eq!(after.min_rtt, before.min_rtt);
    assert_eq!(after.inflight, before.inflight);
    if mode == CongestionMode::Fixed {
      // Fixed interprets `pacing_gain_ppm` as an absolute bytes/second rate.
      assert_eq!(after.pacing_rate, u64::from(cfg.pacing_gain_ppm));
    } else {
      assert!(after.pacing_rate > 0);
    }
  }
  assert_eq!(cc.mode(), CongestionMode::Highspeed);
  OK
}

#[test]
fn balanced_switch_uses_cubic_growth() -> Void {
  let cfg = CongestionConfig::default();
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, t0);
  for step in 1..=6u64 {
    let now = t0 + Duration::from_millis(step * 20);
    feed_ack(&mut cc, now, step, Duration::from_millis(20), step * 1_200);
  }
  cc.switch_mode(CongestionMode::Balanced, t0 + Duration::from_millis(200));
  let before = cc.cwnd();
  feed_ack(
    &mut cc,
    t0 + Duration::from_millis(220),
    7,
    Duration::from_millis(20),
    8_400,
  );
  assert_eq!(cc.state(), CongestionState::CongestionAvoidance);
  assert!(cc.cwnd() >= before);
  assert!(cc.cwnd() <= before + 1_200);
  OK
}

#[test]
fn burst_is_bounded_by_config_and_cwnd() -> Void {
  let cfg = CongestionConfig {
    initial_cwnd: 3_000,
    min_cwnd: 1_000,
    burst_byte_max: 8_192,
    ..CongestionConfig::default()
  };
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Balanced, cfg, t0);
  assert_eq!(cc.decision(t0).burst_byte_max, 3_000);

  cc.on_sent(2_000);
  let open = cc.decision(t0);
  assert!(open.can_send);
  assert_eq!(open.inflight, 2_000);
  cc.on_sent(1_000);
  assert!(!cc.decision(t0).can_send);

  let mut small = cfg;
  small.burst_byte_max = 1_500;
  let other = Congestion::new(CongestionMode::Balanced, small, t0);
  assert_eq!(other.decision(t0).burst_byte_max, 1_500);

  let smooth = Congestion::new(CongestionMode::Smooth, CongestionConfig::default(), t0);
  assert!(smooth.decision(t0).burst_byte_max <= 8 * 1024);
  OK
}

#[test]
fn timeout_floors_window_and_clears_flight() -> Void {
  let cfg = CongestionConfig::default();
  let t0 = Instant::now();
  for mode in [
    CongestionMode::Highspeed,
    CongestionMode::Smooth,
    CongestionMode::Balanced,
    CongestionMode::Fixed,
  ] {
    let mut cc = Congestion::new(mode, cfg, t0);
    for step in 1..=5u64 {
      let now = t0 + Duration::from_millis(step * 20);
      feed_ack(&mut cc, now, step, Duration::from_millis(20), step * 1_200);
    }
    cc.on_sent(5_000);
    cc.on_timeout(t0 + Duration::from_millis(300));
    assert_eq!(cc.inflight(), 0);
    assert!(cc.cwnd() >= cfg.min_cwnd);
    assert!(cc.decision(t0 + Duration::from_millis(300)).can_send);
  }
  OK
}

#[test]
fn path_state_is_independent() -> Void {
  let cfg = CongestionConfig::default();
  let t0 = Instant::now();
  let mut lossy = Congestion::new(CongestionMode::Balanced, cfg, t0);
  let mut clean = Congestion::new(CongestionMode::Balanced, cfg, t0);
  for step in 1..=8u64 {
    let now = t0 + Duration::from_millis(step * 20);
    feed_ack(
      &mut lossy,
      now,
      step,
      Duration::from_millis(20),
      step * 1_200,
    );
    feed_ack(
      &mut clean,
      now,
      step,
      Duration::from_millis(20),
      step * 1_200,
    );
  }
  let clean_before = clean.snapshot();
  lossy.on_loss(LossSample {
    now: t0 + Duration::from_millis(200),
    pkt_num: 9,
    lost_byte: 1_200,
    persistent: false,
  });
  let clean_after = clean.snapshot();
  assert_eq!(lossy.state(), CongestionState::Recovery);
  assert_eq!(clean_after.cwnd, clean_before.cwnd);
  assert_eq!(clean_after.srtt, clean_before.srtt);
  assert_eq!(clean_after.pacing_rate, clean_before.pacing_rate);
  OK
}

#[test]
fn codec_roundtrips() -> Void {
  let cfg = CongestionConfig {
    initial_cwnd: 12_345,
    min_cwnd: 1_234,
    max_cwnd: 9_999_999,
    pacing_gain_ppm: 1_250_000,
    burst_byte_max: 4_096,
    target_queue_delay: Duration::from_millis(10),
    tuning: HighspeedTuning::default(),
  };
  roundtrip(cfg)?;

  let snap = CongestionSnapshot {
    mode: CongestionMode::Smooth,
    cwnd: 12_345,
    ssthresh: 6_789,
    srtt: Duration::from_millis(33),
    min_rtt: Duration::from_millis(21),
    inflight: 123,
    pacing_rate: 456_789,
    queue_delay: Duration::from_millis(7),
    loss_ppm: 321,
    state: CongestionState::ProbeBw,
  };
  roundtrip(snap)?;

  for mode in [
    CongestionMode::Highspeed,
    CongestionMode::Smooth,
    CongestionMode::Balanced,
    CongestionMode::Fixed,
  ] {
    roundtrip(mode)?;
    assert_eq!(CongestionMode::from_u8(mode.as_u8()), Some(mode));
  }
  for state in [
    CongestionState::SlowStart,
    CongestionState::CongestionAvoidance,
    CongestionState::Recovery,
    CongestionState::ProbeBw,
    CongestionState::ProbeRtt,
    CongestionState::Fixed,
  ] {
    roundtrip(state)?;
    assert_eq!(CongestionState::from_u8(state.as_u8()), Some(state));
  }
  OK
}

#[test]
fn unknown_discriminant_is_rejected() -> Void {
  let bad = [9u8];
  let mut r = Reader::new(&bad);
  assert!(CongestionMode::decode(&mut r).is_err());
  let mut r = Reader::new(&bad);
  assert!(CongestionState::decode(&mut r).is_err());
  OK
}

#[test]
fn highspeed_steady_under_250ms_rtt_and_random_loss() -> Void {
  let cfg = CongestionConfig::default();
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, t0);
  let rtt = Duration::from_millis(250);
  let mut peak = 0u64;
  let mut floor = u64::MAX;
  let mut delivered = 0u64;
  for step in 1..=240u64 {
    let now = t0 + Duration::from_millis(step * 250);
    delivered += 12_000;
    // ~3% isolated loss bursts: selective retransmission repairs them, so
    // the rate-decoupled window must never sawtooth the way a loss-based
    // controller would.
    if step % 33 == 0 {
      cc.on_loss(LossSample {
        now,
        pkt_num: step,
        lost_byte: 12_000,
        persistent: false,
      });
    }
    cc.on_ack_with(
      ack_of(now, step, rtt, Duration::ZERO, delivered, 12_000),
      None,
      false,
    );
    if cc.state() != CongestionState::ProbeRtt {
      floor = floor.min(cc.cwnd());
    }
    peak = peak.max(cc.cwnd());
  }
  // The delivery rate sits at 48 KiB/s over a 250ms RTT, so the BDP is
  // 12 KiB: outside the periodic min-RTT probe the window must hold far
  // above the floor while pacing keeps pushing the modelled rate.
  assert!(peak >= 20_000);
  assert!(floor >= 10_000);
  assert!(cc.pacing_rate() >= 30_000);
  OK
}

#[test]
fn highspeed_app_limited_samples_do_not_deflate_model() -> Void {
  let cfg = CongestionConfig::default();
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, t0);
  let rtt = Duration::from_millis(250);
  let mut delivered = 0u64;
  for step in 1..=8u64 {
    let now = t0 + Duration::from_millis(step * 250);
    delivered += 12_000;
    cc.on_ack_with(
      ack_of(now, step, rtt, Duration::ZERO, delivered, 12_000),
      None,
      false,
    );
  }
  assert!(cc.pacing_rate() > 0);
  // The application starves and ACKs trickle in at 4.8 KiB/s. The gate must
  // keep the bandwidth model at the 48 KiB/s measured while it was sending,
  // so pacing and window stay at the level the path really supported.
  for step in 9..=22u64 {
    let now = t0 + Duration::from_millis(step * 250);
    delivered += 1_200;
    cc.on_ack_with(
      ack_of(now, step, rtt, Duration::ZERO, delivered, 1_200),
      None,
      true,
    );
  }
  assert!(cc.pacing_rate() >= 20_000);
  assert!(cc.cwnd() >= 12_000);
  OK
}

#[test]
fn highspeed_extra_acked_compensates_bursty_acks() -> Void {
  let cfg = CongestionConfig::default();
  let t0 = Instant::now();
  let rtt = Duration::from_millis(250);
  // Same 48 KiB/s byte rate on both paths: one sees smooth ACKs, the other
  // sees the same bytes bunched into one large ACK per second. The bunched
  // stream must end with the wider window because the aggregation overshoot
  // is folded into the BDP target as extra_acked credit.
  let mut steady = Congestion::new(CongestionMode::Highspeed, cfg, t0);
  let mut smooth_delivered = 0u64;
  for step in 1..=60u64 {
    let now = t0 + Duration::from_millis(step * 100);
    smooth_delivered += 4_800;
    steady.on_ack_with(
      ack_of(now, step, rtt, Duration::ZERO, smooth_delivered, 4_800),
      None,
      false,
    );
  }
  let mut bursty = Congestion::new(CongestionMode::Highspeed, cfg, t0);
  let mut burst_delivered = 0u64;
  for step in 1..=6u64 {
    let now = t0 + Duration::from_millis(step * 1_000);
    burst_delivered += 48_000;
    bursty.on_ack_with(
      ack_of(now, step, rtt, Duration::ZERO, burst_delivered, 48_000),
      None,
      false,
    );
  }
  assert!(bursty.cwnd() * 3 > steady.cwnd() * 2);
  OK
}

#[test]
fn highspeed_beta_retreat_on_sustained_loss() -> Void {
  let cfg = CongestionConfig::default();
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, t0);
  let rtt = Duration::from_millis(250);
  let mut delivered = 0u64;
  for step in 1..=8u64 {
    let now = t0 + Duration::from_millis(step * 250);
    delivered += 12_000;
    cc.on_ack_with(
      ack_of(now, step, rtt, Duration::ZERO, delivered, 12_000),
      None,
      false,
    );
  }
  let before = cc.cwnd();
  // One persistent burst: a single 0.8x beta step on the short-term bound,
  // never a Reno halving.
  cc.on_loss(LossSample {
    now: t0 + Duration::from_millis(2_050),
    pkt_num: 9,
    lost_byte: 24_000,
    persistent: true,
  });
  let after_one = cc.cwnd();
  assert!(after_one * 100 >= before * 70);
  assert!(after_one * 100 <= before * 90);
  // A second full loss round above the threshold fires the inflight_hi
  // beta retreat; the Cruise headroom then keeps the window under it.
  cc.on_loss(LossSample {
    now: t0 + Duration::from_millis(2_350),
    pkt_num: 10,
    lost_byte: 24_000,
    persistent: true,
  });
  let after_two = cc.cwnd();
  assert!(after_two * 100 >= after_one * 40);
  assert!(after_two * 100 <= after_one * 70);
  assert!(cc.ssthresh() >= cc.cwnd());
  assert!(cc.ssthresh() <= after_one);
  OK
}

#[test]
fn smooth_owd_beats_noisy_rtt() -> Void {
  let cfg = CongestionConfig::default();
  let t0 = Instant::now();
  let rtt = Duration::from_millis(250);
  // Clean OWD keeps the controller growing even though every RTT sample is
  // dominated by reverse-path queueing.
  let mut owd_cc = Congestion::new(CongestionMode::Smooth, cfg, t0);
  for step in 1..=20u64 {
    let now = t0 + Duration::from_millis(step * 250);
    owd_cc.on_ack_with(
      ack(now, step, rtt, Duration::ZERO, step * 1_200),
      Some(Duration::from_millis(2)),
      false,
    );
  }
  assert!(owd_cc.cwnd() > cfg.initial_cwnd);
  // The fallback path reads RTT minus ack_delay: a low base plus later fat
  // RTTs must read as queueing and force the yield.
  let mut rtt_cc = Congestion::new(CongestionMode::Smooth, cfg, t0);
  for step in 1..=8u64 {
    let now = t0 + Duration::from_millis(step * 250);
    rtt_cc.on_ack_with(
      ack(
        now,
        step,
        Duration::from_millis(20),
        Duration::ZERO,
        step * 1_200,
      ),
      None,
      false,
    );
  }
  for step in 9..=20u64 {
    let now = t0 + Duration::from_millis(step * 250);
    rtt_cc.on_ack_with(
      ack(now, step, rtt, Duration::ZERO, step * 1_200),
      None,
      false,
    );
  }
  assert!(rtt_cc.cwnd() < owd_cc.cwnd());
  OK
}

#[test]
fn smooth_current_filter_absorbs_interrupted_samples() -> Void {
  let cfg = CongestionConfig::default();
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Smooth, cfg, t0);
  for step in 1..=4u64 {
    let now = t0 + Duration::from_millis(step * 100);
    cc.on_ack_with(
      ack(
        now,
        step,
        Duration::from_millis(1),
        Duration::ZERO,
        step * 1_200,
      ),
      Some(Duration::from_millis(1)),
      false,
    );
  }
  let before = cc.cwnd();
  // Three interrupted samples: the 4-wide current filter still sees clean
  // ones, so the window keeps ramping.
  for step in 5..=7u64 {
    let now = t0 + Duration::from_millis(step * 100);
    cc.on_ack_with(
      ack(
        now,
        step,
        Duration::from_millis(1),
        Duration::ZERO,
        step * 1_200,
      ),
      Some(Duration::from_millis(50)),
      false,
    );
    assert!(cc.cwnd() >= before);
  }
  // The fourth spike fills the whole filter and must force the yield.
  let now = t0 + Duration::from_millis(800);
  cc.on_ack_with(
    ack(now, 8, Duration::from_millis(1), Duration::ZERO, 9_600),
    Some(Duration::from_millis(50)),
    false,
  );
  assert!(cc.cwnd() < before);
  assert_eq!(cc.state(), CongestionState::CongestionAvoidance);
  OK
}

#[test]
fn smooth_modified_slow_start_exits_at_three_quarters() -> Void {
  let cfg = CongestionConfig::default();
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Smooth, cfg, t0);
  for step in 1..=20u64 {
    let now = t0 + Duration::from_millis(step * 250);
    cc.on_ack_with(
      ack(
        now,
        step,
        Duration::from_millis(250),
        Duration::ZERO,
        step * 1_200,
      ),
      Some(Duration::ZERO),
      false,
    );
  }
  assert_eq!(cc.state(), CongestionState::SlowStart);
  assert_eq!(cc.cwnd(), cfg.initial_cwnd + 20 * 600);
  // Queuing reaches 3/4 of the target: leave the ramp without waiting for
  // any loss.
  for step in 21..=24u64 {
    let now = t0 + Duration::from_millis(step * 250);
    cc.on_ack_with(
      ack(
        now,
        step,
        Duration::from_millis(250),
        Duration::ZERO,
        step * 1_200,
      ),
      Some(Duration::from_millis(8)),
      false,
    );
  }
  assert_eq!(cc.state(), CongestionState::CongestionAvoidance);
  assert_eq!(cc.ssthresh(), cc.cwnd());
  OK
}

#[test]
fn smooth_periodic_slowdown_drains_and_restores() -> Void {
  let cfg = CongestionConfig::default();
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Smooth, cfg, t0);
  // Leave slow start with a mild queue, then cruise below the target.
  for step in 1..=24u64 {
    let now = t0 + Duration::from_millis(step * 250);
    let owd = if step < 21 {
      Duration::ZERO
    } else {
      Duration::from_millis(8)
    };
    cc.on_ack_with(
      ack(
        now,
        step,
        Duration::from_millis(250),
        Duration::ZERO,
        step * 1_200,
      ),
      Some(owd),
      false,
    );
  }
  assert_eq!(cc.state(), CongestionState::CongestionAvoidance);
  let cruise = cc.cwnd();
  // One ACK per second keeps the silence probe disarmed, so at the 60s
  // rhythm the periodic slowdown owns the drain: hold twice the floor
  // window, then restore the saved cruise window.
  let mut restored = 0u64;
  for sec in 25..=120u64 {
    let now = t0 + Duration::from_secs(sec);
    cc.on_ack_with(
      ack(
        now,
        sec,
        Duration::from_millis(250),
        Duration::ZERO,
        sec * 1_200,
      ),
      Some(Duration::from_millis(8)),
      false,
    );
    if sec == 60 {
      assert_eq!(cc.cwnd(), cfg.min_cwnd * 2);
    }
    if sec == 61 {
      restored = cc.cwnd();
      assert!(restored > cfg.min_cwnd * 2);
    }
    if sec == 120 {
      // The rhythm repeats every minute afterwards.
      assert_eq!(cc.cwnd(), cfg.min_cwnd * 2);
    }
  }
  assert!(restored >= cruise);
  OK
}

#[test]
fn tuning_stays_off_the_config_wire() -> Void {
  let mut cfg = CongestionConfig::default();
  cfg.tuning.loss_thresh_ppm = 100_000;
  cfg.tuning.beta_ppm = 750_000;
  let mut buf = [0u8; 64];
  let mut w = Writer::new(&mut buf);
  cfg.encode(&mut w)?;
  let wire = w.finish();
  // Legacy six-field layout: 3 * u64 + 2 * u32 + a microsecond u64.
  assert_eq!(wire.len(), 40);
  let mut r = Reader::new(wire);
  let back = CongestionConfig::decode(&mut r)?;
  assert_eq!(back.initial_cwnd, cfg.initial_cwnd);
  assert_eq!(back.burst_byte_max, cfg.burst_byte_max);
  assert_eq!(back.tuning, HighspeedTuning::default());
  OK
}

#[test]
fn burst_losses_within_rtt_keep_realistic_loss_ppm_and_decay() -> Void {
  let cfg = CongestionConfig::default();
  let t0 = Instant::now();
  let rtt = Duration::from_millis(20);
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, t0);
  // Seed 500 acked packets inside the current window after establishing srtt.
  cc.on_ack_with(
    ack_of(t0, 1, rtt, Duration::ZERO, 1_340, 1_340),
    None,
    false,
  );
  let base_at = t0 + Duration::from_millis(25);
  let mut delivered = 1_340u64;
  for pkt in 2..=501u64 {
    delivered += 1_340;
    cc.on_ack_with(
      ack_of(base_at, pkt, rtt, Duration::ZERO, delivered, 1_340),
      None,
      false,
    );
  }
  // 32 consecutive losses inside the same ACK burst must aggregate against the
  // window's acked bytes instead of pinning loss_ppm near 999,993.
  for i in 0..32u64 {
    cc.on_loss(LossSample {
      now: base_at + Duration::from_millis(1),
      pkt_num: 1_000 + i,
      lost_byte: 1_340,
      persistent: false,
    });
  }
  let peak_ppm = cc.snapshot().loss_ppm;
  // Raw burst ratio is ~6.02% (42,880 / 712,880), smoothed to <2% by the 1/8 EWMA.
  assert!(
    peak_ppm < 20_000,
    "single 32-pkt burst over 500 acked pkts smoothed by EWMA must stay <20,000 ppm, got {peak_ppm} ppm"
  );
  // Entering a pure-loss / PTO window with 0 ACKs must preserve the historical
  // ACK denominator instead of collapsing sample_ppm to 1,000,000.
  let pto_at = base_at + Duration::from_millis(30);
  for i in 0..4u64 {
    cc.on_loss(LossSample {
      now: pto_at + Duration::from_millis(i * 30),
      pkt_num: 1_500 + i,
      lost_byte: 1_340,
      persistent: true,
    });
  }
  let pto_ppm = cc.snapshot().loss_ppm;
  assert!(
    pto_ppm < 30_000,
    "pure-loss PTO windows after ACKed rounds must not collapse to 100%, got {pto_ppm} ppm"
  );
  // Multi-RTT idle gap must decay loss_ppm across quiet windows.
  let after_idle = pto_at + Duration::from_millis(400);
  cc.on_ack_with(
    ack_of(
      after_idle,
      1_999,
      rtt,
      Duration::ZERO,
      delivered + 1_340,
      1_340,
    ),
    None,
    false,
  );
  let quiet_ppm = cc.snapshot().loss_ppm;
  assert!(
    quiet_ppm < pto_ppm / 2,
    "multi-RTT idle gap must decay loss_ppm below {}/2, got {quiet_ppm} ppm",
    pto_ppm
  );
  // Subsequent clean RTT rounds must smoothly decay loss_ppm toward 0.
  let mut now = after_idle + Duration::from_millis(30);
  for round in 0..40u64 {
    now += Duration::from_millis(25);
    delivered += 67_000;
    cc.on_ack_with(
      ack_of(now, 2_000 + round, rtt, Duration::ZERO, delivered, 67_000),
      None,
      false,
    );
  }
  let decayed_ppm = cc.snapshot().loss_ppm;
  assert!(
    decayed_ppm < 500,
    "clean RTT rounds must decay loss_ppm near 0, got {decayed_ppm} ppm"
  );
  OK
}

fn drive_mode(cc: &mut Congestion, t0: Instant) -> CongestionSnapshot {
  cc.on_sent_at(1_200, t0);
  cc.on_ack_with(
    ack(
      t0 + Duration::from_millis(20),
      1,
      Duration::from_millis(20),
      Duration::ZERO,
      1_200,
    ),
    None,
    false,
  );
  cc.on_loss_detail(
    LossSample {
      now: t0 + Duration::from_millis(30),
      pkt_num: 2,
      lost_byte: 1_200,
      persistent: false,
    },
    false,
  );
  let _ = cc.decision(t0 + Duration::from_millis(30));
  let _ = cc.pto();
  cc.snapshot()
}

#[test]
fn congestion_enum_dispatches_all_controllers() -> Void {
  let cfg = CongestionConfig::default();
  let t0 = Instant::now();
  for mode in [
    CongestionMode::Highspeed,
    CongestionMode::Smooth,
    CongestionMode::Balanced,
    CongestionMode::Fixed,
  ] {
    let mut cc = Congestion::new(mode, cfg, t0);
    assert_eq!(drive_mode(&mut cc, t0).mode, mode);
  }
  OK
}

#[test]
fn highspeed_steady_15pct_random_loss_does_not_trim() -> Void {
  let cfg = CongestionConfig {
    initial_cwnd: 120_000,
    ..Default::default()
  };
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, t0);
  let rtt = Duration::from_millis(200);
  let mut delivered = 0u64;
  for round in 1..=30u64 {
    let base = t0 + Duration::from_millis(round * 200);
    // Steady ~15% random non-persistent loss every round with flat RTT:
    // neither queue gradient nor loss slope jumps, so Vivace/LADR stays aggressive.
    for l in 0..3u64 {
      cc.on_loss_detail(
        LossSample {
          now: base + Duration::from_millis(l),
          pkt_num: round * 100 + l,
          lost_byte: 1_200,
          persistent: false,
        },
        false,
      );
    }
    for a in 0..17u64 {
      let at = base + Duration::from_millis(10 + a * 10);
      delivered += 1_200;
      cc.on_ack_with(
        ack_of(
          at,
          round * 100 + 20 + a,
          rtt,
          Duration::ZERO,
          delivered,
          1_200,
        ),
        None,
        false,
      );
    }
  }
  assert!(
    cc.cwnd() >= cfg.initial_cwnd / 2,
    "steady random loss with flat RTT must not collapse cwnd, got {}",
    cc.cwnd()
  );
  assert!(
    cc.pacing_rate() >= 80_000,
    "steady delivery ~102 KiB/s must hold high pacing_rate, got {}",
    cc.pacing_rate()
  );
  OK
}

#[test]
fn highspeed_vivace_queue_gradient_trims_gently() -> Void {
  let cfg = CongestionConfig {
    initial_cwnd: 240_000,
    ..Default::default()
  };
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, t0);
  let mut delivered = 0u64;
  let mut pkt = 1u64;
  let mut now = t0;
  // Establish 40ms baseline RTT and warm up startup with realistic spaced ACKs.
  for _ in 0..6 {
    for _ in 0..8 {
      now += Duration::from_millis(5);
      delivered += 6_000;
      cc.on_ack_with(
        ack_of(
          now,
          pkt,
          Duration::from_millis(40),
          Duration::ZERO,
          delivered,
          6_000,
        ),
        None,
        false,
      );
      pkt += 1;
    }
  }
  let before = cc.cwnd();
  // Queueing builds over two 12-packet bursts (+20ms -> +45ms queue delay).
  for rtt_ms in [65u64, 95u64] {
    for _ in 0..12 {
      now += Duration::from_millis(8);
      delivered += 4_000;
      cc.on_ack_with(
        ack_of(
          now,
          pkt,
          Duration::from_millis(rtt_ms),
          Duration::ZERO,
          delivered,
          4_000,
        ),
        None,
        false,
      );
      pkt += 1;
    }
  }
  let after = cc.cwnd();
  assert!(
    after < before,
    "steep queue gradient must gently trim cwnd: before={before}, after={after}"
  );
  assert!(
    after >= cfg.min_cwnd * 4,
    "Vivace trim must stay gentle above floor, got {after}"
  );
  OK
}

#[test]
fn highspeed_ladr_repeat_loss_trims_gently() -> Void {
  let cfg = CongestionConfig {
    initial_cwnd: 240_000,
    ..Default::default()
  };
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, t0);
  let rtt = Duration::from_millis(50);
  let mut delivered = 0u64;
  for round in 1..=5u64 {
    let now = t0 + Duration::from_millis(round * 50);
    delivered += 12_000;
    cc.on_ack_with(
      ack_of(now, round, rtt, Duration::ZERO, delivered, 12_000),
      None,
      false,
    );
  }
  let before = cc.cwnd();
  // Sudden token-bucket drop with 4 repeat retransmissions (`>=2`-retrans) in one burst.
  let burst_at = t0 + Duration::from_millis(320);
  for i in 0..4u64 {
    cc.on_loss_detail(
      LossSample {
        now: burst_at + Duration::from_millis(i),
        pkt_num: 100 + i,
        lost_byte: 12_000,
        persistent: false,
      },
      true,
    );
  }
  let after = cc.cwnd();
  assert!(
    after < before,
    "LADR repeat-loss burst must trim cwnd: before={before}, after={after}"
  );
  assert!(
    after >= cfg.min_cwnd * 4,
    "LADR trim must avoid Reno collapse, got {after}"
  );
  OK
}

#[test]
fn edt_accumulates_burst_debt_instead_of_truncating_it() -> Void {
  let t0 = Instant::now();
  let cfg = CongestionConfig {
    initial_cwnd: 1 << 20,
    min_cwnd: 2_400,
    burst_byte_max: 4_000,
    ..Default::default()
  };
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, t0);
  cc.on_sent_at(1_200, t0);
  let t1 = t0 + Duration::from_millis(10);
  // 10 KiB / 10 ms sets a pacing rate; Startup doubles it.
  cc.on_ack_with(
    ack_of(
      t1,
      1,
      Duration::from_millis(10),
      Duration::ZERO,
      10_000,
      10_000,
    ),
    None,
    false,
  );
  // The 10 ms gap repaid the first packet's debt and the token bucket is
  // full, so spend the whole bucket first; only then is the next byte paced.
  cc.on_sent_at(u64::from(cfg.burst_byte_max), t1);
  let one_byte = cc.pacing_wait_for(1, t1);
  assert!(one_byte > Duration::ZERO, "pacing rate must be active");
  // A same-instant burst must leave behind real departure debt: the next byte
  // waits for the whole burst, not only for its own transmission time.
  for _ in 0..3_000 {
    cc.on_sent_at(1, t1);
  }
  let after_burst = cc.pacing_wait_for(1, t1);
  assert!(
    after_burst > one_byte * 2,
    "EDT truncated the burst debt: before={one_byte:?}, after={after_burst:?}"
  );
  OK
}

#[test]
fn pacing_wait_for_tracks_tokens_even_when_cwnd_full() -> Void {
  let t0 = Instant::now();
  let cfg = CongestionConfig {
    initial_cwnd: 2_400,
    min_cwnd: 2_400,
    burst_byte_max: 2_770,
    ..Default::default()
  };
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, t0);
  // Before pacing has a rate sample, token wait is zero.
  assert_eq!(cc.pacing_wait_for(1_200, t0), Duration::ZERO);

  // Sample 10_000B / 10ms -> bw = 1_000_000 B/s, Startup rate = 2_000_000 B/s.
  cc.on_sent_at(1_200, t0);
  let t1 = t0 + Duration::from_millis(10);
  cc.on_ack_with(
    ack_of(
      t1,
      1,
      Duration::from_millis(10),
      Duration::ZERO,
      10_000,
      10_000,
    ),
    None,
    false,
  );
  assert_eq!(cc.pacing_wait_for(2_770, t1), Duration::ZERO);

  // Saturate cwnd and empty the bucket so `inflight >= cwnd`.
  let drain = cc.cwnd().max(4_000);
  cc.on_sent_at(drain, t1);
  assert!(cc.inflight() >= cc.cwnd(), "expected cwnd saturated");

  let wait = cc.pacing_wait_for(2_770, t1);
  // EDT keeps up to two buckets of real departure debt, so the wait covers
  // the capped debt plus this request, not a single 2 ms bucket.
  assert!(
    wait > Duration::ZERO && wait <= Duration::from_millis(5),
    "expected bounded positive token-bucket wait even when cwnd is full, got {wait:?}"
  );
  assert_eq!(
    cc.pacing_wait_for(2_770, t1 + wait + Duration::from_micros(5)),
    Duration::ZERO
  );
  OK
}

#[test]
fn highspeed_ack_compression_does_not_spike_bw_or_cwnd() -> Void {
  let cfg = CongestionConfig::default();
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, t0);
  let rtt = Duration::from_millis(100);
  let mut delivered = 0u64;
  for step in 1..=20u64 {
    let now = t0 + Duration::from_millis(step * 20);
    delivered += 2_000;
    cc.on_ack_with(
      ack_of(now, step, rtt, Duration::ZERO, delivered, 2_000),
      None,
      false,
    );
  }
  let base_at = t0 + Duration::from_millis(400);
  for i in 1..=3u64 {
    delivered += 10_000;
    cc.on_ack_with(
      ack_of(
        base_at + Duration::from_micros(i * 100),
        20 + i,
        rtt,
        Duration::ZERO,
        delivered,
        10_000,
      ),
      None,
      false,
    );
  }
  assert!(
    cc.pacing_rate() < 5_000_000,
    "compressed ACKs spiked pacing_rate to {}",
    cc.pacing_rate()
  );
  assert!(
    cc.cwnd() <= 200_000,
    "compressed ACKs teleported cwnd to {}",
    cc.cwnd()
  );
  OK
}

#[test]
fn highspeed_startup_pacing_never_collapses_on_first_small_ack() -> Void {
  let cfg = CongestionConfig::default();
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, t0);
  cc.on_ack_with(
    ack_of(
      t0 + Duration::from_millis(200),
      1,
      Duration::from_millis(200),
      Duration::ZERO,
      1_200,
      1_200,
    ),
    None,
    false,
  );
  assert!(
    cc.pacing_rate() >= 120_000,
    "Startup pacing collapsed to {} on first small ACK",
    cc.pacing_rate()
  );
  OK
}

#[test]
fn highspeed_bw_filter_survives_cruise_under_25pct_loss() -> Void {
  let cfg = CongestionConfig {
    initial_cwnd: 120_000,
    ..Default::default()
  };
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, t0);
  let rtt = Duration::from_millis(180);
  let mut delivered = 0u64;
  let mut now = t0;
  let mut pkt = 1u64;

  // Warm up at ~500 KB/s (10_000 B every 20 ms) across ~1.8 s so Startup exits
  // into Drain / ProbeBW while establishing a ~90 KB BDP.
  for _ in 0..90u64 {
    now += Duration::from_millis(20);
    delivered += 10_000;
    cc.on_ack_with(
      ack_of(now, pkt, rtt, Duration::ZERO, delivered, 10_000),
      None,
      false,
    );
    pkt += 1;
  }

  // Sustain 2.0 s (100 x 20 ms steps) with ~25% random loss (7_500 B delivered +
  // 4 repeat-loss notifications per ~180 ms round, flat RTT, non-persistent).
  for step in 0..100u64 {
    now += Duration::from_millis(20);
    if step % 9 < 4 {
      cc.on_loss_detail(
        LossSample {
          now,
          pkt_num: pkt,
          lost_byte: 1_400,
          persistent: false,
        },
        true,
      );
    }
    delivered += 7_500;
    cc.on_ack_with(
      ack_of(now, pkt, rtt, Duration::ZERO, delivered, 7_500),
      None,
      false,
    );
    pkt += 1;
  }

  assert!(
    cc.cwnd() >= 70_000,
    "cwnd collapsed below ~1x BDP during ProbeBW cruise under 25% loss: {}",
    cc.cwnd()
  );
  assert!(
    cc.pacing_rate() >= 300_000,
    "pacing_rate decayed during ProbeBW cruise under 25% loss: {}",
    cc.pacing_rate()
  );
  OK
}

/// Steady random loss on a queue-free path costs goodput, not window: the
/// controller compensates the delivered rate instead of halving the window.
#[test]
fn highspeed_random_loss_compensates_pacing_rate() -> Void {
  let cfg = CongestionConfig {
    initial_cwnd: 120_000,
    ..Default::default()
  };
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, t0);
  let rtt = Duration::from_millis(200);
  let mut delivered = 0u64;
  let mut pkt = 1u64;
  // Last two seconds of steady-state pacing samples; a full ProbeBW cycle
  // (randomized 2..3 s) always covers a DOWN/CRUISE stretch.
  let mut tail_li: Vec<u64> = Vec::new();
  // ~15% loss (3 x 1200 B lost per 17 x 1200 B acked) with a flat RTT.
  for round in 0..40u64 {
    let now = t0 + Duration::from_millis(round * 200);
    for l in 0..3u64 {
      cc.on_loss_detail(
        LossSample {
          now: now + Duration::from_millis(l),
          pkt_num: pkt,
          lost_byte: 1_200,
          persistent: false,
        },
        false,
      );
      pkt += 1;
    }
    for a in 0..17u64 {
      let at = now + Duration::from_millis(10 + a * 10);
      delivered += 1_200;
      cc.on_sent_at(1_200, at);
      cc.on_ack_with(
        ack_of(at, pkt, rtt, Duration::ZERO, delivered, 1_200),
        None,
        false,
      );
      pkt += 1;
      if tail_li.len() == 10 {
        tail_li.remove(0);
      }
      tail_li.push(cc.pacing_rate());
    }
  }
  // Delivered rate is 17 * 1200 B / 200 ms = 102 KiB/s. Random loss must leave
  // the window intact and inject the retransmission overhead on the wire.
  assert!(
    cc.cwnd() >= cfg.initial_cwnd / 2,
    "random loss collapsed the window: {}",
    cc.cwnd()
  );
  assert!(
    cc.pacing_rate() > 102_000,
    "pacing did not compensate random loss: {}",
    cc.pacing_rate()
  );
  // The ProbeBW cadence is randomized per cycle (draft BBRv3 `pick_probe_wait`),
  // so the instantaneous rate carries a phase term. What must hold in every
  // phase is that the wire rate (20 packets per 200 ms) is scaled by at most the
  // random-loss cap times the probe gain, never by an inflated bandwidth guess.
  const DELIVERED_RATE: u64 = 17 * 1_200 * 5;
  const WIRE_RATE: u64 = 20 * 1_200 * 5;
  const LOSS_CAP_PPM: u64 = 1_250_000;
  const UP_GAIN_PPM: u64 = 1_250_000;
  let ceiling = WIRE_RATE * LOSS_CAP_PPM / 1_000_000 * UP_GAIN_PPM / 1_000_000;
  let tail_min = tail_li.iter().copied().min().unwrap_or(0);
  let tail_peak = tail_li.iter().copied().max().unwrap_or(0);
  assert!(
    tail_min > DELIVERED_RATE,
    "pacing stopped compensating random loss: {tail_min}"
  );
  assert!(
    tail_peak <= ceiling,
    "pacing inflated past wire x loss-cap x probe gain ({ceiling}): {tail_peak}"
  );
  OK
}

/// An ISP trTCM policer lock must not pin the rate forever: while the policer
/// is active the periodic probe is hammered back, and once it lifts the lock is
/// released and the rate climbs back toward the pre-policer bandwidth.
#[test]
fn highspeed_policer_lock_reprobes_after_unlock() -> Void {
  let cfg = CongestionConfig {
    initial_cwnd: 400_000,
    ..Default::default()
  };
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, t0);
  let rtt = Duration::from_millis(100);
  let mut delivered = 0u64;
  let mut pkt = 1u64;
  // 100 Mbps (12.5 MB/s) clean, then a 10 Mbps (1.25 MB/s) trTCM policer, then
  // the policer lifts. `offered` is what the pacer injects per 100 ms round.
  let mut min_locked = u64::MAX;
  for round in 0..72u64 {
    let cap = match round {
      0..12 => 12_500_000u64,
      12..48 => 1_250_000,
      _ => 12_500_000,
    };
    let now = t0 + Duration::from_millis(round * 100);
    let offered = (cc.pacing_rate() / 10).clamp(12_000, 1_250_000);
    let acked = offered.min(cap / 10);
    let lost = offered - acked;
    cc.on_sent_at(offered, now);
    for i in 0..10u64 {
      let at = now + Duration::from_millis(i * 10);
      let ack_byte = acked / 10;
      if ack_byte > 0 {
        delivered += ack_byte;
        cc.on_ack_with(
          ack_of(at, pkt, rtt, Duration::ZERO, delivered, ack_byte as u32),
          None,
          false,
        );
        pkt += 1;
      }
      let lost_byte = lost / 10;
      if lost_byte > 0 {
        cc.on_loss_detail(
          LossSample {
            now: at + Duration::from_millis(1),
            pkt_num: pkt,
            lost_byte: lost_byte as u32,
            persistent: false,
          },
          false,
        );
        pkt += 1;
      }
    }
    if (24..48).contains(&round) {
      min_locked = min_locked.min(cc.pacing_rate());
    }
  }
  assert!(
    min_locked <= 2_500_000,
    "policer never locked near 10 Mbps: min={min_locked} B/s"
  );
  let final_rate = cc.pacing_rate();
  assert!(
    final_rate > min_locked.saturating_mul(2),
    "unlock never re-probed upward: locked={min_locked} now={final_rate}"
  );
  assert!(
    final_rate >= 4_000_000,
    "rate stayed near the stale policer cap: {final_rate} B/s"
  );
  OK
}

#[test]
fn highspeed_shallow_policer_exits_startup_and_guards_loss_spike_boost() -> Void {
  let cfg = CongestionConfig {
    initial_cwnd: 400_000,
    ..Default::default()
  };
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, t0);
  let base_rtt = Duration::from_millis(80);
  let mut delivered = 0u64;
  let mut pkt = 1u64;

  // Establish a baseline clean Startup RTT at 10 MB/s (100 ms per round, zero queue delay).
  for round in 0..3u64 {
    let at = t0 + Duration::from_millis(round * 100);
    cc.on_sent_at(1_000_000, at);
    for _ in 0..80 {
      delivered += 12_500;
      cc.on_ack_with(
        ack_of(at, pkt, base_rtt, Duration::ZERO, delivered, 12_500),
        None,
        false,
      );
      pkt += 1;
    }
  }
  assert_eq!(cc.snapshot().state, CongestionState::SlowStart);

  // Trigger shallow-buffer policer cliff (>=20% loss without queue growth): must leave SlowStart.
  let spike_at = t0 + Duration::from_millis(400);
  cc.on_sent_at(200_000, spike_at);
  for i in 0..10u64 {
    delivered += 12_000;
    cc.on_ack_with(
      ack_of(
        spike_at + Duration::from_millis(i * 10),
        pkt,
        base_rtt,
        Duration::ZERO,
        delivered,
        12_000,
      ),
      None,
      false,
    );
    pkt += 1;
    cc.on_loss_detail(
      LossSample {
        now: spike_at + Duration::from_millis(i * 10 + 1),
        pkt_num: pkt,
        lost_byte: 8_000,
        persistent: false,
      },
      true,
    );
    pkt += 1;
  }
  assert_ne!(
    cc.snapshot().state,
    CongestionState::SlowStart,
    "shallow-queue policer cliff must exit Startup"
  );
  // Loss-spike pacing rate must not inflate above measured pre-spike delivery due to random-loss boost.
  let rate_before = cc.pacing_rate();
  assert!(
    rate_before <= 16_000_000,
    "unexpected random-loss amplification on loss spike: {rate_before}"
  );

  // Now verify `release_lock` respects `pre_lt_bw` by running a brief higher-baseline lock/unlock cycle.
  let mut cc2 = Congestion::new(CongestionMode::Highspeed, cfg, t0);
  let mut del2 = 0u64;
  let mut pkt2 = 1u64;
  // Long enough for a full ProbeBW cycle (randomized 2..3 s) after the unlock.
  for round in 0..90u64 {
    let cap = match round {
      0..8 => 10_000_000u64,
      8..42 => 2_000_000,
      _ => 10_000_000,
    };
    let now = t0 + Duration::from_millis(round * 100);
    let offered = (cc2.pacing_rate() / 10).clamp(24_000, 1_500_000);
    let acked = offered.min(cap / 10);
    let lost = offered - acked;
    cc2.on_sent_at(offered, now);
    for i in 0..10u64 {
      let at = now + Duration::from_millis(i * 10);
      let ab = acked / 10;
      if ab > 0 {
        del2 += ab;
        cc2.on_ack_with(
          ack_of(at, pkt2, base_rtt, Duration::ZERO, del2, ab as u32),
          None,
          false,
        );
        pkt2 += 1;
      }
      let lb = lost / 10;
      if lb > 0 {
        cc2.on_loss_detail(
          LossSample {
            now: at + Duration::from_millis(1),
            pkt_num: pkt2,
            lost_byte: lb as u32,
            persistent: false,
          },
          false,
        );
        pkt2 += 1;
      }
    }
  }
  assert!(
    cc2.pacing_rate() >= 4_000_000,
    "post-unlock rate failed to recover toward pre-lock baseline: {}",
    cc2.pacing_rate()
  );
  OK
}

#[test]
fn mul_div_matches_u128_reference_across_the_overflow_boundary() -> Void {
  // Exercises the shift/subtract wide-division fallback: the fast `u64`
  // product path never sees these inputs.
  let mut seed = 0x1234_5678_9ABC_DEF0_u64;
  let mut next = || {
    seed ^= seed << 13;
    seed ^= seed >> 7;
    seed ^= seed << 17;
    seed
  };
  for _ in 0..2_000 {
    let a = next();
    let b = next();
    let den = next() | 1;
    let want = u64::try_from((u128::from(a) * u128::from(b)) / u128::from(den)).unwrap_or(u64::MAX);
    assert_eq!(mul_div(a, b, den), want, "a={a} b={b} den={den}");
  }
  assert_eq!(mul_div(u64::MAX, u64::MAX, u64::MAX), u64::MAX);
  assert_eq!(mul_div(1 << 32, 1 << 32, 1 << 32), 1 << 32);
  assert_eq!(mul_div(1 << 32, 1 << 32, 1), u64::MAX);
  assert_eq!(mul_div_ppm(u64::MAX, 1_000_000), u64::MAX);
  OK
}
