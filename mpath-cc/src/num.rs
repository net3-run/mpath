use std::time::Duration;

use crate::time::micro;

const PPM_DEN: u128 = 1_000_000;
const NS_DEN: u128 = 1_000_000_000;

/// `a * b / c` using 64-bit multiplication fast path with 128-bit fallback.
/// A zero divisor is treated as one so callers never divide by zero.
#[inline]
pub fn mul_div(a: u64, b: u64, c: u64) -> u64 {
  let d = c.max(1);
  if let Some(prod) = a.checked_mul(b) {
    return prod / d;
  }
  let value = u128::from(a) * u128::from(b) / u128::from(d);
  u64::try_from(value).unwrap_or(u64::MAX)
}

/// Fast `a * b / 1_000_000` with constant divisor to avoid runtime `__udivti3`.
#[inline]
pub fn mul_div_ppm(a: u64, b: u64) -> u64 {
  if let Some(prod) = a.checked_mul(b) {
    return prod / 1_000_000;
  }
  let value = (u128::from(a) * u128::from(b)) / PPM_DEN;
  u64::try_from(value).unwrap_or(u64::MAX)
}

/// Fast `a * b / 1_000_000_000` with constant divisor to avoid runtime `__udivti3`.
#[inline]
pub fn mul_div_ns(a: u64, b: u64) -> u64 {
  if let Some(prod) = a.checked_mul(b) {
    return prod / 1_000_000_000;
  }
  let value = (u128::from(a) * u128::from(b)) / NS_DEN;
  u64::try_from(value).unwrap_or(u64::MAX)
}

/// Bytes per second for `byte` transferred over `dur`.
#[inline]
pub fn byte_per_sec(byte: u64, dur: Duration) -> u64 {
  mul_div(byte, 1_000_000, micro(dur))
}
