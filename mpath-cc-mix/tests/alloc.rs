use std::{
  alloc::{GlobalAlloc, Layout, System},
  sync::atomic::{AtomicUsize, Ordering},
  time::{Duration, Instant},
};

use aok::{OK, Void};
use mpath_cc::{AckSample, CongestionConfig, CongestionMode};
use mpath_cc_mix::Congestion;

/// Counts every allocator entry so the steady-state ACK path can be asserted
/// allocation free.
static ALLOC_CNT: AtomicUsize = AtomicUsize::new(0);

struct Counting;

unsafe impl GlobalAlloc for Counting {
  unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
    ALLOC_CNT.fetch_add(1, Ordering::Relaxed);
    unsafe { System.alloc(layout) }
  }

  unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
    unsafe { System.dealloc(ptr, layout) }
  }

  unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
    ALLOC_CNT.fetch_add(1, Ordering::Relaxed);
    unsafe { System.realloc(ptr, layout, new_size) }
  }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

fn feed(cc: &mut Congestion, t0: Instant, step: u64, owd: Option<Duration>, app_limited: bool) {
  let now = t0 + Duration::from_millis(step * 10);
  let sample = AckSample {
    now,
    pkt_num: step,
    acked_byte: 1_200,
    rtt: Duration::from_millis(10),
    ack_delay: Duration::ZERO,
    delivered: step * 1_200,
    delivered_time: now,
  };
  cc.on_ack_with(sample, owd, app_limited);
  cc.on_sent(1_200);
  let _ = cc.decision(now);
}

#[test]
fn steady_state_ack_does_not_allocate() -> Void {
  let t0 = Instant::now();
  // Every controller plus the two `on_ack_with` extensions must hold a
  // steady state without touching the allocator.
  let cases = [
    (CongestionMode::Balanced, None, false),
    (CongestionMode::Highspeed, None, false),
    (CongestionMode::Highspeed, None, true),
    (CongestionMode::Smooth, None, false),
    (
      CongestionMode::Smooth,
      Some(Duration::from_millis(3)),
      false,
    ),
  ];
  for (mode, owd, app_limited) in cases {
    let mut cc = Congestion::new(mode, CongestionConfig::default(), t0);
    for step in 1..=64u64 {
      feed(&mut cc, t0, step, owd, app_limited);
    }

    let before = ALLOC_CNT.load(Ordering::Relaxed);
    for step in 65..=256u64 {
      feed(&mut cc, t0, step, owd, app_limited);
    }
    let after = ALLOC_CNT.load(Ordering::Relaxed);
    assert_eq!(after, before, "steady-state {mode:?} ACK path allocated");
  }
  OK
}
