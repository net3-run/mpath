//! `SkipSeq` retirement bookkeeping: dedupe is exact and the table is bounded.
//!
//! A retirement is only removed once the peer's cumulative `una` covers it, so
//! the sender may re-emit the same `(slot, seq)` many times. Tracking that with
//! a linear scan per emission made the transmit path O(n) in the queue length;
//! the dedupe keys now live in a bounded set that must always mirror the rows.

use std::time::Instant;

use aok::{OK, Void};
use mpath_core::{MpConfig, MpSession, Role};

/// Mirrors `PENDING_SKIP_CAP`: no more retirements than this may be tracked.
const CAP: usize = 8_192;

#[test]
fn skip_dedupe_is_exact_and_bounded() -> Void {
  let now = Instant::now();
  let mut sess = MpSession::new(Role::Client, MpConfig::default(), vec![40211], now)?;
  assert_eq!(sess.debug_skip_state(), (0, 0));

  // Re-noting one retirement never adds a second row, across slots.
  sess.debug_skip_note(0, 7);
  sess.debug_skip_note(0, 7);
  sess.debug_skip_note(1, 7);
  sess.debug_skip_note(1, 7);
  assert_eq!(sess.debug_skip_state(), (2, 2));
  assert!(!sess.debug_skip_duplicate());

  // Push three times the capacity in distinct keys. Rows and dedupe keys stay
  // in lockstep and both stay capped, so the table cannot grow without bound.
  for seq in 0..(CAP as u32 * 3) {
    sess.debug_skip_note(0, seq);
    let (rows, keys) = sess.debug_skip_state();
    assert_eq!(rows, keys, "dedupe keys drifted from rows at seq {seq}");
    assert!(rows <= CAP, "retirement table grew past its cap: {rows}");
  }
  assert_eq!(sess.debug_skip_state(), (CAP, CAP));
  assert!(
    !sess.debug_skip_duplicate(),
    "retirement table holds a duplicate (slot, seq)"
  );

  // Re-noting already tracked keys is a no-op and cannot grow past the cap.
  for seq in 0..(CAP as u32) {
    sess.debug_skip_note(0, seq);
  }
  assert_eq!(sess.debug_skip_state(), (CAP, CAP));

  // `una` confirmation drops exactly the covered rows and keeps the dedupe set
  // in sync, so a later re-note of the same seq is tracked again.
  sess.debug_skip_confirm(0, 4_096);
  let (rows, keys) = sess.debug_skip_state();
  assert_eq!(rows, keys);
  assert!(!sess.debug_skip_duplicate());
  assert!(
    rows < CAP,
    "confirming una must release retirements below it: {rows}"
  );
  sess.debug_skip_note(0, 0);
  assert_eq!(sess.debug_skip_state(), (rows + 1, keys + 1));
  assert!(!sess.debug_skip_duplicate());
  OK
}
