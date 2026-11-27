use std::time::Duration;

use crate::time::micro;

const PPM_DEN: u64 = 1_000_000;
const NS_DEN: u64 = 1_000_000_000;

/// Divides the 128-bit product `hi:lo` by `den` using shift/subtract only.
///
/// `u128 / u64` lowers to the `__udivti3` libcall even when the divisor is a
/// constant, which is unacceptable on the ACK path. The quotient saturates at
/// `u64::MAX`; callers already clamp their result.
#[inline]
fn div_wide(hi: u64, lo: u64, den: u64) -> u64 {
  let den = den.max(1);
  if hi >= den {
    return u64::MAX;
  }
  let den = u128::from(den);
  let mut rem = u128::from(hi);
  let mut quo = 0u64;
  for shift in (0..64).rev() {
    rem = (rem << 1) | u128::from((lo >> shift) & 1);
    quo <<= 1;
    if rem >= den {
      rem -= den;
      quo |= 1;
    }
  }
  quo
}

/// 128-bit-product division with a 64-bit divisor, no software libcall.
#[inline]
fn mul_wide_div(a: u64, b: u64, den: u64) -> u64 {
  let prod = u128::from(a) * u128::from(b);
  div_wide((prod >> 64) as u64, prod as u64, den)
}

/// `a * b / c` using 64-bit multiplication fast path with 128-bit fallback.
/// A zero divisor is treated as one so callers never divide by zero.
#[inline]
pub fn mul_div(a: u64, b: u64, c: u64) -> u64 {
  let d = c.max(1);
  if let Some(prod) = a.checked_mul(b) {
    return prod / d;
  }
  mul_wide_div(a, b, d)
}

/// Fast `a * b / 1_000_000` with constant divisor to avoid runtime `__udivti3`.
#[inline]
pub fn mul_div_ppm(a: u64, b: u64) -> u64 {
  if let Some(prod) = a.checked_mul(b) {
    return prod / 1_000_000;
  }
  mul_wide_div(a, b, PPM_DEN)
}

/// Fast `a * b / 1_000_000_000` with constant divisor to avoid runtime `__udivti3`.
#[inline]
pub fn mul_div_ns(a: u64, b: u64) -> u64 {
  if let Some(prod) = a.checked_mul(b) {
    return prod / 1_000_000_000;
  }
  mul_wide_div(a, b, NS_DEN)
}

/// Bytes per second for `byte` transferred over `dur`.
#[inline]
pub fn byte_per_sec(byte: u64, dur: Duration) -> u64 {
  mul_div(byte, 1_000_000, micro(dur))
}
