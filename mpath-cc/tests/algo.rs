use std::time::{Duration, Instant};

use aok::{OK, Void};
use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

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
