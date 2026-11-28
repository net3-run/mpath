use std::time::{Duration, Instant};

use aok::{OK, Void};
use mpath_cc::{
  AckSample, Congestion, CongestionConfig, CongestionMode, CongestionState, CoreState, LossSample,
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
