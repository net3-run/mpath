//! Adaptive parity ladder: measured loss raises the density rung, quiet decay
//! lowers it one step at a time.
//!
//! The ladder must stay a pure sender-side decision: changing `K`/`R` may
//! reset an uncommitted block but must never stall data pacing or consume a
//! reliable wire sequence number.

use aok::{OK, Void};
use mpath_core::fec::{FEC_MAX_PARITY, FecEncoder, FecParityFrame};

fn push_block(enc: &mut FecEncoder, first_seq: u32) -> [Option<FecParityFrame>; FEC_MAX_PARITY] {
  let mut out = [None, None];
  enc.apply_ratio();
  for off in 0..u32::from(enc.group_len()) {
    enc.push_data(first_seq + off, &[0x5a; 48]);
  }
  let emitted = enc.flush(&mut out);
  assert_eq!(emitted, usize::from(enc.parity_cnt()));
  out
}

/// Feeds `windows` synthetic acked-packet windows of 128 packets each.
fn feed(
  enc: &mut FecEncoder,
  rcv: &mut u64,
  windows: u32,
  recovered_per_win: u32,
  lost_per_win: u32,
) {
  for _ in 0..windows {
    for _ in 0..lost_per_win {
      enc.on_loss_signal();
    }
    *rcv += u64::from(recovered_per_win);
    enc.on_ack_feedback(*rcv, 128);
  }
}

fn overhead_ppm(enc: &FecEncoder) -> u32 {
  u32::from(enc.parity_cnt()) * 1_000_000 / u32::from(enc.group_len())
}

#[test]
fn fec_ladder_raises_on_demand_and_decays_slowly() -> Void {
  let mut enc = FecEncoder::new(8, 1);
  let mut rcv = 0u64;
  assert_eq!(
    (enc.group_len(), enc.parity_cnt(), enc.adapt_level()),
    (8, 1, 0)
  );

  // No demand: configured ratio, one parity per eight data symbols.
  let out = push_block(&mut enc, 0);
  assert!(out[0].is_some() && out[1].is_none());

  // ~10% measured loss raises the rung one step to `R == 2`, not to the
  // densest ladder entry.
  feed(&mut enc, &mut rcv, 1, 12, 2);
  assert!(enc.adapt_level() >= 1, "demand did not raise the ladder");
  enc.apply_ratio();
  assert_eq!(enc.parity_cnt(), 2);
  assert!(
    overhead_ppm(&enc) <= 250_000,
    "first rung must stay within the 25% overhead bound"
  );

  // A sustained ~25% loss climbs further, but every step is bounded by the
  // measured demand and the ladder keeps rising monotonically.
  let first_rung = enc.adapt_level();
  let first_ppm = overhead_ppm(&enc);
  feed(&mut enc, &mut rcv, 2, 32, 8);
  assert!(enc.adapt_level() > first_rung);
  enc.apply_ratio();
  assert!(overhead_ppm(&enc) > first_ppm);

  // A quiet acked window decays exactly one rung after 1024 acked packets.
  let rung = enc.adapt_level();
  feed(&mut enc, &mut rcv, 8, 0, 0);
  assert_eq!(enc.adapt_level(), rung - 1, "quiet decay must be one step");

  // Enough quiet windows walk all the way back to the configured pair.
  feed(&mut enc, &mut rcv, 8 * u32::from(rung), 0, 0);
  assert_eq!(enc.adapt_level(), 0);
  enc.apply_ratio();
  assert_eq!((enc.group_len(), enc.parity_cnt()), (8, 1));
  OK
}

#[test]
fn fec_overhead_bounded_at_two_loss_levels() -> Void {
  let mut bounds = [0u32; 2];
  for (idx, loss_ppm) in [40_000u32, 100_000].into_iter().enumerate() {
    let mut enc = FecEncoder::new(8, 1);
    let mut rcv = 0u64;
    // Recovered holes per 128 acked packets at the given loss rate.
    let recovered = 128 * loss_ppm / (1_000_000 - loss_ppm);
    for _ in 0..32 {
      feed(&mut enc, &mut rcv, 1, recovered, 0);
    }
    enc.apply_ratio();
    let overhead = overhead_ppm(&enc);
    bounds[idx] = overhead;
    assert!(
      overhead <= 250_000,
      "parity overhead {overhead} ppm above the 25% bound at {loss_ppm} ppm loss"
    );
    assert!(
      overhead >= loss_ppm,
      "parity overhead {overhead} ppm does not track {loss_ppm} ppm loss"
    );
  }
  assert!(
    bounds[1] >= bounds[0],
    "denser loss must not lower the parity target: {bounds:?}"
  );
  OK
}

#[test]
fn fec_ladder_never_disables_configured_parity() -> Void {
  let mut enc = FecEncoder::new(8, 0);
  let mut rcv = 0u64;
  feed(&mut enc, &mut rcv, 4, 32, 8);
  enc.push_data(0, &[0; 32]);
  assert!(!enc.is_enabled());
  assert_eq!(enc.adapt_level(), 0);

  // Disabled encoders never emit even after feedback.
  let mut out = [None, None];
  assert_eq!(enc.flush(&mut out), 0);
  OK
}

#[test]
fn fec_ladder_reset_counter_does_not_spike_parity() -> Void {
  let mut enc = FecEncoder::new(8, 1);
  let mut rcv = 0u64;
  feed(&mut enc, &mut rcv, 2, 24, 8);
  let rung = enc.adapt_level();
  assert!(rung > 0);
  // Peer restart: counter drops. Re-baseline without fabricating demand.
  enc.on_ack_feedback(0, 128);
  assert_eq!(enc.adapt_level(), rung);
  enc.on_ack_feedback(0, 128);
  assert_eq!(enc.adapt_level(), rung);
  OK
}
