use std::time::{Duration, Instant};

use aok::{OK, Void};
use mpath_cc::{AckSample, CongestionConfig, CongestionMode, LossSample};
use mpath_cc_balanced::Balanced;

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

#[test]
fn balanced_from_core_and_recovery_work() -> Void {
  let t0 = Instant::now();
  let mut cc = Balanced::new(CongestionConfig::default(), t0);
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
  let restored = Balanced::from_core(core, t0 + Duration::from_millis(45));
  assert_eq!(restored.cwnd(), core.cwnd);
  OK
}
