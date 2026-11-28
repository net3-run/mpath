//! Adaptive parity ladder: recovery feedback raises `(K, R)`, quiet decays it.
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

#[test]
fn fec_ladder_raises_on_demand_and_decays_slowly() -> Void {
  let mut enc = FecEncoder::new(8, 1);
  assert_eq!(
    (enc.group_len(), enc.parity_cnt(), enc.adapt_level()),
    (8, 1, 0)
  );

  // No demand: configured ratio, one parity per eight data symbols.
  let out = push_block(&mut enc, 0);
  assert!(out[0].is_some() && out[1].is_none());

  // First recovery feedback raises the level; the extra parity appears at the
  // next block boundary.
  enc.on_ack_feedback(1, 8);
  assert_eq!(enc.adapt_level(), 1);
  enc.apply_ratio();
  enc.push_data(8, &[0x11; 48]);
  assert_eq!(enc.parity_cnt(), 2);
  assert_eq!(enc.group_len(), 8);

  // A second recovery inside the demand window jumps to the densest level:
  // two parity symbols plus halved blocks.
  enc.on_ack_feedback(2, 1);
  assert_eq!(enc.adapt_level(), 2);
  // The pending block still flushes, then the shortened block starts.
  let mut out = [None, None];
  assert_eq!(enc.flush(&mut out), 2);
  assert_eq!(out[0].as_ref().map(|p| p.data_cnt), Some(1));

  // Fill the shortened block; both parity symbols must be emitted.
  enc.apply_ratio();
  for seq in 9..13 {
    enc.push_data(seq, &[0x33; 48]);
  }
  assert_eq!((enc.group_len(), enc.parity_cnt()), (4, 2));
  let mut out = [None, None];
  assert_eq!(enc.flush(&mut out), 2);
  assert_eq!(out[0].as_ref().map(|p| p.data_cnt), Some(4));
  assert!(out[1].is_some());

  // One quiet acked-packet window only drops one level: hysteresis keeps
  // protection around after a loss burst.
  enc.on_ack_feedback(2, 1024);
  assert_eq!(enc.adapt_level(), 2, "level 2 needs 2x the quiet window");
  enc.on_ack_feedback(2, 1024);
  assert_eq!(enc.adapt_level(), 1);
  enc.on_ack_feedback(2, 1023);
  assert_eq!(enc.adapt_level(), 1);
  enc.on_ack_feedback(2, 1);
  assert_eq!(enc.adapt_level(), 0);
  enc.apply_ratio();
  enc.push_data(12, &[0x55; 48]);
  assert_eq!((enc.group_len(), enc.parity_cnt()), (8, 1));
  OK
}

#[test]
fn fec_ladder_never_disables_configured_parity() -> Void {
  let mut enc = FecEncoder::new(8, 0);
  enc.on_ack_feedback(10, 8);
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
  enc.on_ack_feedback(1000, 8);
  assert_eq!(enc.adapt_level(), 1);
  // Peer restart: counter drops. Re-baseline without fabricating demand.
  enc.on_ack_feedback(0, 8);
  assert_eq!(enc.adapt_level(), 1);
  enc.on_ack_feedback(0, 8);
  assert_eq!(enc.adapt_level(), 1);
  OK
}
