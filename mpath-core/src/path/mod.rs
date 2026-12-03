mod ack;
mod flight;
mod link;
mod pmtud;
mod rack;
mod recv;
mod recv_book;
mod sent;

use std::{
  mem::size_of,
  time::{Duration, Instant},
};

pub(crate) use ack::{AckBatch, AckMeta, REORDER_PKT};
pub(crate) use flight::FlightRing;
pub(crate) use link::LinkPath;
pub(crate) use pmtud::PmtudState;
pub(crate) use rack::LostEntry;
pub(crate) use recv::RecvBitmap;
pub(crate) use recv_book::PathRecv;
pub(crate) use sent::{SentBody, SentPacket};

use crate::delay::PathDelaySensor;

/// Sentinel nanosecond offset representing an unset relative timestamp.
pub(crate) const UNSET_NS: u64 = u64::MAX;
/// Wire length of one inline `SkipSeq` frame (`tag + slot + seq`).
pub(crate) const INLINE_SKIP_LEN: usize = 6;
/// Fixed ring capacity for recent lost-packet tracking (spurious loss detection).
const LOST_RING_LEN: usize = 32;
/// Max age of lost-ring entries before expiry in microseconds (5s).
const LOST_ENTRY_TTL_US: u32 = 5_000_000;
const UNSET_U32: u32 = u32::MAX;

/// Converts `now` to a bounded relative nanosecond offset from `base`.
#[must_use]
#[inline]
pub(crate) fn rel_ns(base: Instant, now: Instant) -> u64 {
  u64::try_from(now.saturating_duration_since(base).as_nanos())
    .unwrap_or(UNSET_NS - 1)
    .min(UNSET_NS - 1)
}

/// Converts a valid relative nanosecond offset back into an absolute `Instant`.
#[must_use]
#[inline]
pub(crate) fn abs_instant(base: Instant, ns: u64) -> Instant {
  base + Duration::from_nanos(ns)
}

// Compile-time hot-path footprint guards preventing accidental struct bloat.
const _: () = {
  assert!(size_of::<SentBody>() <= 64);
  assert!(size_of::<SentPacket>() <= 104);
  assert!(size_of::<RecvBitmap>() <= 560);
  assert!(size_of::<FlightRing>() <= 112);
  assert!(size_of::<PathDelaySensor>() <= 48);
  assert!(size_of::<PmtudState>() <= 88);
  // Two `CoreState` lanes carry an 8-byte EDT reciprocal each; the cap keeps
  // accidental bloat out without rejecting that pacing state.
  assert!(size_of::<LinkPath>() <= 2624);
};

/// Lifecycle of one `(link, remote)` pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathState {
  /// Awaiting probe or handshake confirmation.
  Probe,
  /// Handshake or probe ack observed; primary data path.
  Active,
  /// Standby fallback path (e.g. reliable TCP), enabled when no healthy Active path fits.
  Standby,
  /// Draining remaining packets prior to permanent closure.
  Draining,
  /// Permanently closed or lost path; never resurrected.
  Closed,
}

impl PathState {
  /// True when the path can still carry session traffic (`Active` or `Standby`).
  #[must_use]
  #[inline]
  pub const fn is_live(self) -> bool {
    matches!(self, Self::Active | Self::Standby)
  }

  /// Stable numeric code used by status snapshots and logs.
  #[must_use]
  pub const fn code(self) -> u8 {
    match self {
      Self::Probe => 0,
      Self::Active => 1,
      Self::Standby => 2,
      Self::Draining => 3,
      Self::Closed => 4,
    }
  }

  /// Inverse of [`PathState::code`].
  #[must_use]
  pub const fn from_code(code: u8) -> Option<Self> {
    match code {
      0 => Some(Self::Probe),
      1 => Some(Self::Active),
      2 => Some(Self::Standby),
      3 => Some(Self::Draining),
      4 => Some(Self::Closed),
      _ => None,
    }
  }
}
