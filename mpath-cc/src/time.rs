use std::time::{Duration, Instant};

use mpath_codec::{Reader, Result, Writer};

use crate::num::mul_div;

/// Whole microseconds of `value`, saturating beyond the `u64` range.
#[inline]
pub fn micro(value: Duration) -> u64 {
  u64::try_from(value.as_micros()).unwrap_or(u64::MAX)
}

/// Scales `dur` by `num / den` in whole microseconds.
#[must_use]
#[inline]
pub fn mul_dur(dur: Duration, num: u64, den: u64) -> Duration {
  Duration::from_micros(mul_div(micro(dur), num, den))
}

/// Add `span` to `now`, falling back to `now` instead of panicking when the
/// wire-supplied span is unreasonably large.
#[inline]
pub fn deadline(now: Instant, span: Duration) -> Instant {
  now.checked_add(span).unwrap_or(now)
}

#[inline]
pub(crate) fn write_micro(w: &mut Writer<'_>, value: Duration) -> Result<()> {
  w.u64_be(micro(value))
}

#[inline]
pub(crate) fn read_micro(r: &mut Reader<'_>) -> Result<Duration> {
  Ok(Duration::from_micros(r.u64_be()?))
}
