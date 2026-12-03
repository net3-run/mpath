use std::time::{Duration, Instant};

use crate::grid::Screen;

mod client;
mod frag;
mod frame;
mod host;
mod user;

pub use client::{HostUpdate, SspClient};
pub use frame::{FrameCodec, HostFrame};
pub use host::SspHost;
pub use user::{UserAction, UserEvent, UserMsg};

pub(super) const COALESCE_DELAY: Duration = Duration::from_millis(8);
pub(super) const SEND_INTERVAL_MIN: Duration = Duration::from_millis(20);
pub(super) const SEND_INTERVAL_MAX: Duration = Duration::from_millis(250);
pub(super) const ACK_TIMEOUT_MIN: Duration = Duration::from_millis(40);
pub(super) const ACK_TIMEOUT_MAX: Duration = Duration::from_millis(1000);
/// Delayed-ACK budget added to the retransmission timer (matches the client's delayed ack).
pub(super) const ACK_DELAY: Duration = Duration::from_millis(25);
pub(super) const MAX_HOST_SNAPSHOT_CNT: usize = 32;
pub(super) const MAX_USER_EVENT_CNT: usize = 256;
pub(super) const MAX_PAYLOAD_BYTES: usize = 4 * 1024 * 1024;
pub(super) const FRAG_HDR_LEN: usize = 12;

/// Smallest body a sender packs into one fragment (see `fragment_payload`), used to size the
/// fragment cap so a legitimate maximum-size frame is never rejected.
pub(super) const MIN_FRAG_BODY: usize = 256;
/// Upper bound for fragments in one frame. The header is attacker-controlled, so this caps the
/// reassembly buffer a single forged datagram can allocate while still admitting the largest
/// frame the encoder can produce at the smallest fragment body.
pub(super) const MAX_FRAG_CNT: u16 = (MAX_PAYLOAD_BYTES / MIN_FRAG_BODY) as u16;
/// Frames are reassembled in parallel slots so an early fragment of frame `N+1` arriving on a
/// faster path cannot destroy the partial fragments of frame `N`.
pub(super) const FRAG_SLOT_CNT: usize = 4;
/// Synchronized-output mode (`DEC 2026`) may hold a frame back for at most this long: enough to
/// make a TUI redraw atomic, short enough that a missing `?2026l` cannot freeze the session.
pub(super) const SYNC_OUTPUT_HOLD_MAX: Duration = Duration::from_millis(120);
pub(super) const COMPRESS_MIN_BYTES: usize = 96;
/// Only diffs below this size are worth comparing against the acked base: on large frames the
/// extra encode costs more than the potential resend saving.
pub(super) const PROSPECTIVE_MAX_BYTES: usize = 1000;
/// Extra bytes a diff from the acked base may cost before the cheaper optimistic base wins.
pub(super) const PROSPECTIVE_SLACK: usize = 100;
pub(super) const DEFAULT_SSP_RTT_US: u64 = 20_000;

#[inline]
pub(super) fn send_interval(rtt_us: u64) -> Duration {
  Duration::from_micros(rtt_us / 2).clamp(SEND_INTERVAL_MIN, SEND_INTERVAL_MAX)
}

#[inline]
pub(super) fn ack_timeout(rtt_var_us: u64) -> Duration {
  let micros = rtt_var_us
    .saturating_mul(4)
    .saturating_add(u64::try_from(ACK_DELAY.as_micros()).unwrap_or(u64::MAX));
  Duration::from_micros(micros).clamp(ACK_TIMEOUT_MIN, ACK_TIMEOUT_MAX)
}

/// Mosh's prospective-resend choice: prefer the diff from the acked state when it is shorter, or
/// when it only costs a bounded amount and still fits in a small datagram.
#[inline]
pub(super) fn prospective_preferred(ack_len: usize, optimistic_len: usize) -> bool {
  ack_len <= optimistic_len
    || (ack_len < PROSPECTIVE_MAX_BYTES
      && ack_len < optimistic_len.saturating_add(PROSPECTIVE_SLACK))
}
pub(super) struct Snapshot {
  pub(super) num: u64,
  pub(super) sent_at: Instant,
  pub(super) screen: Screen,
}
