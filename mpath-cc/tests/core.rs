use std::time::{Duration, Instant};

use aok::{OK, Void};
use mpath_cc::{
  AckSample, CongestionConfig, CongestionMode, CongestionState, CoreState, LossSample,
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
