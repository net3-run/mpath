use std::time::{Duration, Instant};

use aok::{OK, Void};
use mpath_cc::{AckSample, CongestionConfig, CongestionMode};
use mpath_cc_smooth::Smooth;

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

#[test]
fn smooth_yields_on_owd_inflation() -> Void {
  let t0 = Instant::now();
  let mut cc = Smooth::new(CongestionConfig::default(), t0);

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
