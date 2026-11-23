use std::time::{Duration, Instant};

use aok::{OK, Void};
use mpath_cc::{AckSample, CongestionConfig, CongestionMode, LossSample};
use mpath_cc_fixed::Fixed;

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
  let mut cc = Fixed::new(cfg, t0);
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

  let round = Fixed::from_core(cc.into_core(), t0 + Duration::from_millis(35));
  assert_eq!(round.cwnd(), cwnd0);
  OK
}
