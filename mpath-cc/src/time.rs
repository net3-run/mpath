use std::time::Duration;

use mpath_codec::{Reader, Result, Writer};

/// Whole microseconds of `value`, saturating beyond the `u64` range.
#[inline]
pub fn micro(value: Duration) -> u64 {
  u64::try_from(value.as_micros()).unwrap_or(u64::MAX)
}

#[inline]
pub(crate) fn write_micro(w: &mut Writer<'_>, value: Duration) -> Result<()> {
  w.u64_be(micro(value))
}

#[inline]
pub(crate) fn read_micro(r: &mut Reader<'_>) -> Result<Duration> {
  Ok(Duration::from_micros(r.u64_be()?))
}
