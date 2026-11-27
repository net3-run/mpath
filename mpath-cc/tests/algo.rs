use std::time::{Duration, Instant};

use aok::{OK, Void};
use mpath_cc::{
  AckSample, Congestion, CongestionConfig, CongestionMode, CongestionState, CoreState, LossSample,
  MSS_BYTE, WindowedMax, mul_div,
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
  core.pacing_rate = 100_000;
  assert_eq!(core.bucket_cap(), 2 * MSS_BYTE);
  core.pacing_rate = 300_000;
  assert_eq!(core.bucket_cap(), 4 * MSS_BYTE);
  core.pacing_rate = 10_000_000;
  assert_eq!(core.bucket_cap(), 20_000);
  core.pacing_rate = 100_000_000;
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

  // WindowedMax must expire all intermediate slots after a long idle jump.
  let span = Duration::from_millis(20);
  let mut wm = WindowedMax::<4>::new(t0);
  assert_eq!(wm.record(5_000_000, span, t0), 5_000_000);
  assert_eq!(
    wm.record(100_000, span, t0 + Duration::from_millis(120)),
    100_000
  );
  assert_eq!(mul_div(12_000, 3, 4), 9_000);
  assert_eq!(mul_div(u64::MAX / 2, 5, 2), u64::MAX);
  OK
}
