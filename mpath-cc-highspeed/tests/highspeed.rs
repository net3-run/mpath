use std::time::{Duration, Instant};

use aok::{OK, Void};
use mpath_cc::{AckSample, CongestionConfig, CongestionMode, LossSample};
use mpath_cc_highspeed::Highspeed;

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

#[test]
fn highspeed_holds_rate_under_moderate_random_loss() -> Void {
  let t0 = Instant::now();
  let mut cc = Highspeed::new(CongestionConfig::default(), t0);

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

  let cloned = Highspeed::from_core(cc.into_core(), t0 + Duration::from_secs(3));
  assert!(cloned.cwnd() > 0);
  OK
}
