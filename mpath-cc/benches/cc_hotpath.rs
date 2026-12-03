//! Criterion benchmarks for the per-packet congestion-control hot path.
//!
//! Each mode is primed to a steady state, then one ACK, one `decision`, and
//! one send timestamp are measured per iteration.

use std::{
  hint::black_box,
  time::{Duration, Instant},
};

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode};

/// Packets primed before the measured ACK round.
const PRIME_PKT: u64 = 200;
/// Virtual spacing between primed ACKs.
const STEP: Duration = Duration::from_millis(10);
/// Path RTT used by every sample.
const RTT: Duration = Duration::from_millis(40);
/// Bytes per packet.
const PKT_BYTE: u32 = 1_200;

fn prime(mode: CongestionMode) -> (Congestion, Instant) {
  let t0 = Instant::now();
  let mut cc = Congestion::new(mode, CongestionConfig::default(), t0);
  let mut now = t0;
  for pkt in 1..=PRIME_PKT {
    now = t0 + STEP * pkt as u32;
    cc.on_ack(AckSample {
      now,
      pkt_num: pkt,
      acked_byte: PKT_BYTE,
      rtt: RTT,
      ack_delay: Duration::ZERO,
      delivered: pkt * u64::from(PKT_BYTE),
      delivered_time: now,
    });
    cc.on_sent_at(u64::from(PKT_BYTE), now);
  }
  (cc, now)
}

fn bench_mode(c: &mut Criterion) {
  let mut group = c.benchmark_group("mpath_cc");
  for (name, mode) in [
    ("highspeed", CongestionMode::Highspeed),
    ("smooth", CongestionMode::Smooth),
    ("balanced", CongestionMode::Balanced),
  ] {
    group.bench_function(name, |b| {
      b.iter_batched(
        || prime(mode),
        |(mut cc, now)| {
          let now = now + STEP;
          let pkt = PRIME_PKT + 1;
          cc.on_ack(AckSample {
            now,
            pkt_num: pkt,
            acked_byte: PKT_BYTE,
            rtt: RTT,
            ack_delay: Duration::ZERO,
            delivered: pkt * u64::from(PKT_BYTE),
            delivered_time: now,
          });
          black_box(cc.decision(now));
          cc.on_sent_at(u64::from(PKT_BYTE), now);
        },
        BatchSize::SmallInput,
      );
    });
  }
  group.finish();
}

criterion_group!(bench_suite, bench_mode);
criterion_main!(bench_suite);
