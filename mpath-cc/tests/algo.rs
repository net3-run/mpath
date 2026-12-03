use std::time::{Duration, Instant};

use aok::{OK, Void};
use mpath_cc::{
  AckSample, Congestion, CongestionConfig, CongestionMode, CongestionState, CoreState,
  DeliveryRateEstimator, HighspeedTuning, LossSample, MSS_BYTE, MinMax, RateSample, mul_div,
};

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

#[test]
fn fixed_keeps_window_and_pacing_constant() -> Void {
  let t0 = Instant::now();
  let cfg = CongestionConfig {
    pacing_gain_ppm: 250_000,
    ..CongestionConfig::default()
  };
  let mut cc = Congestion::new(CongestionMode::Fixed, cfg, t0);
  let cwnd0 = cc.cwnd();
  cc.on_ack(AckSample {
    now: t0 + Duration::from_millis(15),
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(15),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: t0 + Duration::from_millis(15),
  });
  cc.on_loss(LossSample {
    now: t0 + Duration::from_millis(30),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: true,
  });
  assert_eq!(cc.cwnd(), cwnd0);
  assert_eq!(cc.pacing_rate(), 250_000);
  assert_eq!(cc.snapshot().mode, CongestionMode::Fixed);

  let round = Congestion::from_core(
    CongestionMode::Fixed,
    cc.into_core(),
    t0 + Duration::from_millis(35),
  );
  assert_eq!(round.cwnd(), cwnd0);
  OK
}

#[test]
fn balanced_from_core_and_recovery_work() -> Void {
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Balanced, CongestionConfig::default(), t0);
  let before = cc.cwnd();

  cc.on_ack(AckSample {
    now: t0 + Duration::from_millis(20),
    pkt_num: 1,
    acked_byte: 2_400,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 2_400,
    delivered_time: t0 + Duration::from_millis(20),
  });
  assert!(cc.cwnd() > before);

  cc.on_loss(LossSample {
    now: t0 + Duration::from_millis(40),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });
  assert_eq!(cc.snapshot().mode, CongestionMode::Balanced);
  let core = cc.into_core();
  let restored = Congestion::from_core(
    CongestionMode::Balanced,
    core,
    t0 + Duration::from_millis(45),
  );
  assert_eq!(restored.cwnd(), core.cwnd);
  OK
}

#[test]
fn smooth_yields_on_owd_inflation() -> Void {
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Smooth, CongestionConfig::default(), t0);

  for step in 1..=16u64 {
    let now = t0 + Duration::from_millis(step * 20);
    cc.on_ack_with(
      AckSample {
        now,
        pkt_num: step,
        acked_byte: 1_200,
        rtt: Duration::from_millis(20),
        ack_delay: Duration::ZERO,
        delivered: step * 1_200,
        delivered_time: now,
      },
      Some(Duration::from_millis(10)),
      false,
    );
  }
  let peak = cc.cwnd();

  for step in 17..=24u64 {
    let now = t0 + Duration::from_millis(step * 20);
    cc.on_ack_with(
      AckSample {
        now,
        pkt_num: step,
        acked_byte: 1_200,
        rtt: Duration::from_millis(60),
        ack_delay: Duration::ZERO,
        delivered: step * 1_200,
        delivered_time: now,
      },
      Some(Duration::from_millis(50)),
      false,
    );
  }
  assert!(cc.cwnd() < peak);
  assert_eq!(cc.snapshot().mode, CongestionMode::Smooth);
  OK
}

#[test]
fn highspeed_holds_rate_under_moderate_random_loss() -> Void {
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, CongestionConfig::default(), t0);

  for step in 1..=40u64 {
    let now = t0 + Duration::from_millis(step * 50);
    cc.on_sent_at(1_200, now);
    cc.on_ack_with(
      AckSample {
        now,
        pkt_num: step,
        acked_byte: 1_200,
        rtt: Duration::from_millis(50),
        ack_delay: Duration::ZERO,
        delivered: step * 1_200,
        delivered_time: now,
      },
      None,
      false,
    );
    if step % 6 == 0 {
      cc.on_loss_detail(
        LossSample {
          now,
          pkt_num: step + 1000,
          lost_byte: 1_200,
          persistent: false,
        },
        false,
      );
    }
  }
  assert_eq!(cc.snapshot().mode, CongestionMode::Highspeed);
  assert!(cc.cwnd() > CongestionConfig::default().min_cwnd);

  let cloned = Congestion::from_core(
    CongestionMode::Highspeed,
    cc.into_core(),
    t0 + Duration::from_secs(3),
  );
  assert!(cloned.cwnd() > 0);
  OK
}

#[test]
fn highspeed_from_core_preserves_first_min_rtt() -> Void {
  let t0 = Instant::now();
  let balanced = Congestion::new(CongestionMode::Balanced, CongestionConfig::default(), t0);
  let core = balanced.into_core();
  assert!(core.min_rtt.is_none());

  let mut hs = Congestion::from_core(CongestionMode::Highspeed, core, t0);
  let rtt = Duration::from_millis(40);
  let ack_now = t0 + rtt;
  hs.on_sent_at(1_200, t0);
  hs.on_ack(AckSample {
    now: ack_now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt,
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: ack_now,
  });
  assert_eq!(hs.snapshot().min_rtt, rtt);
  OK
}

#[test]
fn bucket_cap_tiers_ecn_ce_and_spurious_refund_work() -> Void {
  let t0 = Instant::now();
  let cfg = CongestionConfig::default();
  let mut core = CoreState::new(cfg, t0, CongestionState::SlowStart);
  core.set_pacing_rate(100_000);
  assert_eq!(core.bucket_cap(), 2 * MSS_BYTE);
  core.set_pacing_rate(300_000);
  assert_eq!(core.bucket_cap(), 4 * MSS_BYTE);
  core.set_pacing_rate(10_000_000);
  assert_eq!(core.bucket_cap(), 20_000);
  core.set_pacing_rate(100_000_000);
  assert_eq!(core.bucket_cap(), u64::from(cfg.burst_byte_max));

  for mode in [
    CongestionMode::Highspeed,
    CongestionMode::Balanced,
    CongestionMode::Smooth,
  ] {
    let mut cc = Congestion::new(mode, cfg, t0);
    let rtt = Duration::from_millis(20);
    cc.on_sent_at(2_400, t0);
    cc.on_ack(AckSample {
      now: t0 + rtt,
      pkt_num: 1,
      acked_byte: 2_400,
      rtt,
      ack_delay: Duration::ZERO,
      delivered: 2_400,
      delivered_time: t0 + rtt,
    });
    let before = cc.cwnd();
    let ecn_at = t0 + Duration::from_millis(40);
    cc.on_ecn_ce(ecn_at);
    let after = cc.cwnd();
    assert!(
      after < before,
      "{mode:?} ECN CE did not trim cwnd: before={before} after={after}"
    );
    assert_eq!(cc.snapshot().loss_ppm, 0);
    // Cooldown prevents double cut within 1 RTT.
    cc.on_ecn_ce(ecn_at + Duration::from_millis(5));
    assert_eq!(cc.cwnd(), after);
  }

  let mut hs = Congestion::new(CongestionMode::Highspeed, cfg, t0);
  hs.on_sent_at(2_400, t0);
  hs.on_ack(AckSample {
    now: t0 + Duration::from_millis(20),
    pkt_num: 1,
    acked_byte: 2_400,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 2_400,
    delivered_time: t0 + Duration::from_millis(20),
  });
  hs.on_loss(LossSample {
    now: t0 + Duration::from_millis(25),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });
  let inflight_after_loss = hs.inflight();
  assert!(hs.snapshot().loss_ppm > 0);
  hs.refund_spurious_loss(1_200);
  assert_eq!(hs.inflight(), inflight_after_loss);
  assert_eq!(hs.snapshot().loss_ppm, 0);

  // MinMax must expire all intermediate slots after a long idle jump.
  let mut mm = MinMax::new(80_000);
  assert_eq!(mm.update_max(0, 5_000_000), 5_000_000);
  assert_eq!(mm.update_max(120_000, 100_000), 100_000);
  assert_eq!(mul_div(12_000, 3, 4), 9_000);
  assert_eq!(mul_div(u64::MAX / 2, 5, 2), u64::MAX);
  OK
}

#[test]
fn delivery_rate_ack_compression_fairness() -> Void {
  let mut est = DeliveryRateEstimator::new();
  let mut flight1 = Vec::with_capacity(11);
  // Flight 1: 11 x 1,200 B packets paced at 1.2 MB/s over 0..=10 ms.
  for seq in 0..=10u32 {
    let sent_ns = u64::from(seq) * 1_000_000;
    let st = est.on_packet_sent(seq, sent_ns, seq == 0);
    flight1.push((seq, sent_ns, st));
  }
  // Flight 1 ACKs stall in reverse queue, then arrive compressed around 20..20.5 ms.
  let mut rs1 = RateSample::default();
  for (idx, (seq, sent_ns, st)) in flight1.into_iter().enumerate() {
    let ack_ns = 20_000_000 + (idx as u64) * 50_000;
    est.on_packet_acked(seq, 1_200, sent_ns, st, ack_ns, &mut rs1);
  }
  est.finalize_sample(&mut rs1);
  assert!(rs1.valid);

  // Flight 2: 10 x 1,200 B packets sent over 21..=30 ms (1.2 MB/s), immediately
  // after flight 1 ACKs updated `first_sent_ns = 10 ms` and `delivered_ns = 20.5 ms`.
  // ACKs compressed to ~10.5 ms (`ack_elapsed_us` < `send_elapsed_us` = 20 ms).
  let mut flight2 = Vec::with_capacity(10);
  for seq in 11..=20u32 {
    let sent_ns = u64::from(seq + 10) * 1_000_000;
    let st = est.on_packet_sent(seq, sent_ns, false);
    flight2.push((seq, sent_ns, st));
  }
  let mut rs = RateSample::default();
  for (idx, (seq, sent_ns, st)) in flight2.into_iter().enumerate() {
    let ack_ns = 30_500_000 + (idx as u64) * 50_000;
    est.on_packet_acked(seq, 1_200, sent_ns, st, ack_ns, &mut rs);
  }
  est.finalize_sample(&mut rs);
  assert!(rs.valid);
  assert!(
    rs.send_elapsed_us > rs.ack_elapsed_us,
    "expected send_elapsed_us ({}) > ack_elapsed_us ({})",
    rs.send_elapsed_us,
    rs.ack_elapsed_us
  );
  assert_eq!(rs.interval_us, rs.send_elapsed_us);
  // 20*1200 - prior_delivered(10*1200) = 12,000 B across >= 20 ms send interval (never compressed 2x/10x).
  assert!(
    rs.delivery_rate <= 1_400_000,
    "ACK compression inflated delivery rate: {}",
    rs.delivery_rate
  );

  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, CongestionConfig::default(), t0);
  cc.on_ack_rate(
    AckSample {
      now: t0 + Duration::from_millis(31),
      pkt_num: 20,
      acked_byte: 12_000,
      rtt: Duration::from_millis(50),
      ack_delay: Duration::ZERO,
      delivered: est.delivered(),
      delivered_time: t0 + Duration::from_millis(31),
    },
    Some(rs),
    None,
    false,
  );
  assert!(
    cc.pacing_rate() < 4_000_000,
    "pacing rate overshot under compressed ACKs: {}",
    cc.pacing_rate()
  );
  OK
}

#[test]
fn nichols_minmax_expiry_and_promotion() -> Void {
  let mut max_f = MinMax::new(10);
  assert_eq!(max_f.update_max(0, 1_000), 1_000);
  assert_eq!(max_f.update_max(3, 700), 1_000);
  assert_eq!(max_f.update_max(6, 400), 1_000);
  // Once t=0 expires (> 10), 2nd-best 700 must promote immediately.
  assert_eq!(max_f.update_max(11, 200), 700);
  // Once t=3 expires (> 10), 3rd-best 400 promotes cleanly.
  assert_eq!(max_f.update_max(14, 100), 400);

  let mut min_f = MinMax::new(10);
  assert_eq!(min_f.update_min(0, 100), 100);
  assert_eq!(min_f.update_min(3, 300), 100);
  assert_eq!(min_f.update_min(6, 600), 100);
  assert_eq!(min_f.update_min(11, 900), 300);
  assert_eq!(min_f.update_min(14, 1_200), 600);
  OK
}

#[test]
fn edt_small_packet_pacing_precision() -> Void {
  let t0 = Instant::now();
  let cfg = CongestionConfig {
    max_cwnd: 1_000_000,
    ..CongestionConfig::default()
  };
  let mut core = CoreState::new(cfg, t0, CongestionState::CongestionAvoidance);
  core.cwnd = 1_000_000;
  core.set_pacing_rate(1_000_000); // 1 MB/s
  core.restart_pacing(t0);

  let cap = core.bucket_cap();
  let mut now = t0;
  for _ in 0..500 {
    let wait = core.pacing_wait_for(64, now);
    if !wait.is_zero() {
      now += wait;
    }
    core.on_sent_at(64, now);
    core.inflight = 0;
  }
  let paced_bytes = (500 * 64u64).saturating_sub(cap);
  let expect_us = mul_div(paced_bytes, 1_000_000, core.pacing_rate());
  let actual_us = now.saturating_duration_since(t0).as_micros() as u64;
  let err_pct = actual_us.abs_diff(expect_us) * 100 / expect_us.max(1);
  assert!(
    err_pct <= 3,
    "EDT small-packet pacing drifted: actual={actual_us}us expect={expect_us}us"
  );
  OK
}

#[test]
fn edt_reciprocal_matches_exact_division() -> Void {
  let t0 = Instant::now();
  let cfg = CongestionConfig {
    max_cwnd: 1_000_000,
    ..CongestionConfig::default()
  };
  let mut core = CoreState::new(cfg, t0, CongestionState::CongestionAvoidance);
  core.cwnd = 1_000_000;
  // A rate that does not divide 1e9, so floor(reciprocal) errors would show.
  let rate = 3_333_333u64;
  core.set_pacing_rate(rate);
  core.restart_pacing(t0);
  // Drain the full bucket so the next byte waits for its own transmission.
  let cap = core.bucket_cap();
  core.on_sent_at(cap, t0);
  for byte in [1u64, 64, 1_337, 9_999, 65_535] {
    // `pacing_wait_for` paces at most one bucket worth of bytes per call; larger
    // packets are allowed to burst the remainder, so compare against the same cap.
    let want = byte.min(cap);
    let wait_ns = u64::try_from(core.pacing_wait_for(byte, t0).as_nanos())?;
    let exact_ns = mul_div(want, 1_000_000_000, rate);
    assert!(
      wait_ns.abs_diff(exact_ns) <= 1,
      "reciprocal drift for {byte} B (want {want}): got {wait_ns} ns, exact {exact_ns} ns"
    );
  }
  OK
}

#[test]
fn smooth_many_acks_in_one_rtt_do_not_collapse_window() -> Void {
  let t0 = Instant::now();
  let cfg = CongestionConfig::default();
  let mut cc = Congestion::new(CongestionMode::Smooth, cfg, t0);
  let base = Duration::from_millis(20);
  for step in 1..=4u64 {
    let now = t0 + Duration::from_millis(step * 20);
    cc.on_ack_with(
      AckSample {
        now,
        pkt_num: step,
        acked_byte: 1_200,
        rtt: base,
        ack_delay: Duration::ZERO,
        delivered: step * 1_200,
        delivered_time: now,
      },
      Some(base),
      false,
    );
  }
  let before = cc.cwnd();
  // One whole RTT of ACKs at 12 ms of queueing over the 10 ms target. The
  // correct LEDBAT++ decrease is `acked * excess / target` per ACK, so a full
  // window of ACKs removes only ~`cwnd * excess / target` in total. Applying
  // `cwnd * excess / target` to every ACK would halve the window ten times.
  let queued = base + Duration::from_millis(12);
  let acked = u32::try_from(before / 10)?;
  let now = t0 + Duration::from_millis(120);
  for step in 5..=14u64 {
    cc.on_ack_with(
      AckSample {
        now,
        pkt_num: step,
        acked_byte: acked,
        rtt: queued,
        ack_delay: Duration::ZERO,
        delivered: step * u64::from(acked),
        delivered_time: now,
      },
      Some(queued),
      false,
    );
  }
  let after = cc.cwnd();
  assert!(
    after.saturating_mul(2) >= before,
    "one RTT of ACKs collapsed cwnd: {before} -> {after}"
  );
  assert!(after >= cfg.min_cwnd);
  OK
}

#[test]
fn rfc9002_pto_and_integer_cubic_growth() -> Void {
  let t0 = Instant::now();
  let mut core = CoreState::new(CongestionConfig::default(), t0, CongestionState::SlowStart);
  assert_eq!(core.pto(), Duration::from_secs(1));

  core.note_rtt(Duration::from_millis(40));
  core.ack_delay = Duration::from_millis(2);
  // srtt=40ms, rttvar=20ms => 40 + 4*20 + clamp(2ms, 25ms..50ms) = 145ms.
  assert_eq!(core.pto(), Duration::from_millis(145));

  core.rttvar = Duration::from_micros(100);
  core.ack_delay = Duration::from_millis(80);
  // min_var = 1ms, cap_max_ack_delay = 50ms => 40 + 1 + 50 = 91ms.
  assert_eq!(core.pto(), Duration::from_millis(91));

  let mut cubic = Congestion::new(CongestionMode::Balanced, CongestionConfig::default(), t0);
  let rtt = Duration::from_millis(20);
  let mut delivered = 0u64;
  let mss32 = MSS_BYTE as u32;
  for step in 1..=10u64 {
    delivered += 4 * MSS_BYTE;
    let now = t0 + rtt * (step as u32);
    cubic.on_sent_at(4 * MSS_BYTE, now);
    cubic.on_ack(AckSample {
      now,
      pkt_num: step,
      acked_byte: 4 * mss32,
      rtt,
      ack_delay: Duration::ZERO,
      delivered,
      delivered_time: now,
    });
  }
  let peak_before_loss = cubic.cwnd();
  cubic.on_loss(LossSample {
    now: t0 + Duration::from_millis(220),
    pkt_num: 11,
    lost_byte: mss32,
    persistent: false,
  });
  let after_loss = cubic.cwnd();
  assert!(after_loss < peak_before_loss);

  let mut prev = after_loss;
  for step in 12..=72u64 {
    let now = t0 + Duration::from_millis(220) + rtt * ((step - 11) as u32);
    let acked = 2 * MSS_BYTE;
    delivered += acked;
    cubic.on_sent_at(acked, now);
    cubic.on_ack(AckSample {
      now,
      pkt_num: step,
      acked_byte: 2 * mss32,
      rtt,
      ack_delay: Duration::ZERO,
      delivered,
      delivered_time: now,
    });
    assert!(cubic.cwnd() >= prev, "CUBIC cwnd regressed on step {step}");
    prev = cubic.cwnd();
  }
  assert!(
    prev > after_loss,
    "CUBIC failed to grow after loss recovery"
  );
  OK
}

/// The LEDBAT delay filter keeps integer microsecond samples. A stamp that
/// were only 32 bits would wrap every ~49.7 days, making an ancient sample
/// look fresh and pinning the base RTT to a stale minimum forever.
#[test]
fn stale_delay_samples_expire_past_the_u32_millisecond_horizon() -> Void {
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Smooth, CongestionConfig::default(), t0);
  note_owd(&mut cc, t0, 1, 20);
  note_owd(&mut cc, t0, 11, 30);
  assert_eq!(cc.min_rtt(), Duration::from_millis(20));

  // Cross the 2^32 ms boundary: the 20/30 ms samples are ancient now, so the
  // 200 ms sample must set a new base instead of hiding behind them.
  note_owd(&mut cc, t0, (1u64 << 32) + 1_000, 200);
  assert_eq!(cc.min_rtt(), Duration::from_millis(200));
  assert_eq!(cc.snapshot().queue_delay, Duration::ZERO);
  OK
}

#[test]
fn set_tuning_updates_core_and_reads_back() -> Void {
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, CongestionConfig::default(), t0);
  let raw = HighspeedTuning {
    loss_thresh_ppm: 50_000,
    beta_ppm: 700_000,
    loss_round_streak_min: 5,
    startup_gain_ppm: 2_500_000,
    up_gain_ppm: 1_500_000,
    down_gain_ppm: 500_000,
    cwnd_gain_ppm: 2_200_000,
    headroom_ppm: 900_000,
  };
  let want = raw.sanitized();

  cc.set_tuning(raw);

  assert_eq!(cc.tuning(), want, "tuning() must reflect sanitized value");
  assert_eq!(
    cc.core_ref().tuning,
    want,
    "core_ref() must expose the same sanitized tuning"
  );
  assert_ne!(
    want,
    HighspeedTuning::default(),
    "test tuning must differ from the default to prove mutation"
  );
  OK
}

fn note_owd(cc: &mut Congestion, t0: Instant, at_ms: u64, owd_ms: u64) {
  let at = t0 + Duration::from_millis(at_ms);
  cc.on_ack_with(
    AckSample {
      now: at,
      pkt_num: at_ms,
      acked_byte: 1_200,
      rtt: Duration::from_millis(owd_ms),
      ack_delay: Duration::ZERO,
      delivered: at_ms * 1_200,
      delivered_time: at,
    },
    Some(Duration::from_millis(owd_ms)),
    false,
  );
}

#[test]
fn ecn_ce_cancels_probe_rtt_restore() -> Void {
  let t0 = Instant::now();
  for mode in [CongestionMode::Highspeed, CongestionMode::Smooth] {
    let mut cc = Congestion::new(mode, CongestionConfig::default(), t0);
    let seed_at = t0 + Duration::from_secs(1);
    cc.on_ack(AckSample {
      now: seed_at,
      pkt_num: 1,
      acked_byte: 2_400,
      rtt: Duration::from_millis(20),
      ack_delay: Duration::ZERO,
      delivered: 2_400,
      delivered_time: seed_at,
    });
    let prior = cc.cwnd();

    // Trigger ProbeRtt: Highspeed after 10s, Smooth after 60s.
    let probe_at = t0 + Duration::from_secs(62);
    cc.on_ack(AckSample {
      now: probe_at,
      pkt_num: 2,
      acked_byte: 1_200,
      rtt: Duration::from_millis(20),
      ack_delay: Duration::ZERO,
      delivered: 3_600,
      delivered_time: probe_at,
    });
    assert_eq!(
      cc.state(),
      CongestionState::ProbeRtt,
      "{mode:?} did not enter ProbeRtt"
    );
    assert!(cc.cwnd() < prior);

    cc.on_ecn_ce(probe_at + Duration::from_millis(1));
    assert_ne!(cc.state(), CongestionState::ProbeRtt);

    let after_deadline = probe_at + Duration::from_millis(300);
    cc.on_ack(AckSample {
      now: after_deadline,
      pkt_num: 3,
      acked_byte: 1_200,
      rtt: Duration::from_millis(20),
      ack_delay: Duration::ZERO,
      delivered: 4_800,
      delivered_time: after_deadline,
    });
    assert!(
      cc.cwnd() < prior,
      "{mode:?} restored stale prior_cwnd ({prior}) after ECN-CE during ProbeRtt: {}",
      cc.cwnd()
    );
  }
  OK
}

#[test]
fn smooth_delay_filter_advances_epoch_past_long_idle() -> Void {
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Smooth, CongestionConfig::default(), t0);
  note_owd(&mut cc, t0, 1, 20);

  // Jump 25 minutes (> 10-minute ring span) and record a 10 ms baseline.
  let resume_ms = 25 * 60_000 + 1;
  note_owd(&mut cc, t0, resume_ms, 10);
  assert_eq!(cc.min_rtt(), Duration::from_millis(10));

  // Subsequent samples 100 ms later must preserve the 10 ms baseline instead of
  // repeatedly wiping the ring due to an under-advanced `base_epoch_us`.
  note_owd(&mut cc, t0, resume_ms + 100, 50);
  assert_eq!(cc.min_rtt(), Duration::from_millis(10));
  OK
}

#[test]
fn loss_window_clears_stale_last_win_after_quiet_gap() -> Void {
  let t0 = Instant::now();
  let mut core = CoreState::new(CongestionConfig::default(), t0, CongestionState::SlowStart);
  core.note_ack(&AckSample {
    now: t0,
    pkt_num: 1,
    acked_byte: 20_000,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 20_000,
    delivered_time: t0,
  });
  core.note_loss(&LossSample {
    now: t0 + Duration::from_millis(1),
    pkt_num: 2,
    lost_byte: 10_000,
    persistent: false,
  });
  assert!(core.round_loss().0 > 0);

  // Advance across multiple quiet windows (`extra_quiet > 0`).
  let later = t0 + Duration::from_millis(100);
  core.note_ack(&AckSample {
    now: later,
    pkt_num: 3,
    acked_byte: 20_000,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 40_000,
    delivered_time: later,
  });
  assert_eq!(core.round_loss(), (0, 0));
  OK
}

#[test]
fn smooth_at_exact_target_delay_does_not_shrink_cwnd() -> Void {
  let t0 = Instant::now();
  let cfg = CongestionConfig::default();
  let mut cc = Congestion::new(CongestionMode::Smooth, cfg, t0);
  let target_ms = u64::try_from(cfg.target_queue_delay.as_millis())?;
  // Establish 20 ms base delay and flush the 4-sample current filter at target delay.
  for step in 1..=6u64 {
    note_owd(&mut cc, t0, step * 20, 20);
  }
  for step in 7..=10u64 {
    note_owd(&mut cc, t0, step * 20, 20 + target_ms);
  }
  assert_eq!(cc.state(), CongestionState::CongestionAvoidance);
  let steady = cc.cwnd();

  for step in 11..=18u64 {
    note_owd(&mut cc, t0, step * 20, 20 + target_ms);
  }
  assert_eq!(cc.cwnd(), steady);
  OK
}

#[test]
fn switch_to_highspeed_after_elapsed_time_retains_bw() -> Void {
  let t0 = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Balanced, CongestionConfig::default(), t0);
  let rtt = Duration::from_millis(20);
  let mut delivered = 0u64;
  // Run Balanced for 6 seconds so `now` is well past the 2.5s MinMax window.
  for step in 1..=300u64 {
    let now = t0 + Duration::from_millis(step * 20);
    delivered += 12_000;
    cc.on_ack(AckSample {
      now,
      pkt_num: step,
      acked_byte: 12_000,
      rtt,
      ack_delay: Duration::ZERO,
      delivered,
      delivered_time: now,
    });
  }
  let switch_at = t0 + Duration::from_millis(6_020);
  cc.switch_mode(CongestionMode::Highspeed, switch_at);
  let pre_rate = cc.pacing_rate();
  assert!(pre_rate > 0);

  // A small ACK 20 ms later must not wipe the inherited bandwidth via a stale `t=0` seed.
  let ack_at = switch_at + Duration::from_millis(20);
  cc.on_ack(AckSample {
    now: ack_at,
    pkt_num: 301,
    acked_byte: 1_200,
    rtt,
    ack_delay: Duration::ZERO,
    delivered: delivered + 1_200,
    delivered_time: ack_at,
  });
  assert!(
    cc.pacing_rate() * 2 >= pre_rate,
    "inherited pacing collapsed on first ACK after switch: before={pre_rate}, after={}",
    cc.pacing_rate()
  );
  OK
}
