use std::{
  sync::OnceLock,
  time::{Duration, Instant},
};

use mpath_codec::{Reader, Result, Writer};

use crate::num::mul_div;

/// Process-wide origin for encoding opaque `Instant` values. Decoding restores
/// an instant relative to the same origin, so a value encoded and decoded in
/// one process round-trips up to microsecond truncation.
fn epoch() -> Instant {
  static EPOCH: OnceLock<Instant> = OnceLock::new();
  *EPOCH.get_or_init(Instant::now)
}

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

/// Instants are encoded as a signed nanosecond offset from the process origin,
/// so one created before the first encode still survives the round-trip.
/// Durations on the wire stay microsecond based.
pub(crate) fn write_instant(w: &mut Writer<'_>, at: Instant) -> Result<()> {
  let origin = epoch();
  let offset = match at.checked_duration_since(origin) {
    Some(ahead) => i64::try_from(ahead.as_nanos()).unwrap_or(i64::MAX),
    None => -i64::try_from(origin.duration_since(at).as_nanos()).unwrap_or(i64::MAX),
  };
  w.u64_be(offset as u64)
}

pub(crate) fn read_instant(r: &mut Reader<'_>) -> Result<Instant> {
  let raw = r.u64_be()? as i64;
  let origin = epoch();
  let span = Duration::from_nanos(raw.unsigned_abs());
  let at = if raw >= 0 {
    origin.checked_add(span)
  } else {
    origin.checked_sub(span)
  };
  Ok(at.unwrap_or(origin))
}
