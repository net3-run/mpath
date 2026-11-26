use std::time::Duration;

use crate::time::micro;

/// `a * b / c` in 128-bit arithmetic, saturating to `u64::MAX`.
/// A zero divisor is treated as one so callers never divide by zero.
#[inline]
pub fn mul_div(a: u64, b: u64, c: u64) -> u64 {
  let value = u128::from(a) * u128::from(b) / u128::from(c.max(1));
  u64::try_from(value).unwrap_or(u64::MAX)
}

/// Bytes per second for `byte` transferred over `dur`.
#[inline]
pub fn byte_per_sec(byte: u64, dur: Duration) -> u64 {
  mul_div(byte, 1_000_000, micro(dur))
}
