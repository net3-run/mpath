use std::time::Duration;

use mpath_codec::{Decode, Encode, Reader, Result, Writer};

use crate::time::{read_micro, write_micro};

/// What the scheduler may send on one path right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SendDecision {
  /// Whether the congestion window has room. When false the caller waits for
  /// an ACK rather than scheduling a timer.
  pub can_send: bool,
  /// Time still to wait before the next pacing window opens.
  pub pacing_delay: Duration,
  pub cwnd: u64,
  pub inflight: u64,
  /// Batch cap for one wakeup; never above the configured cap or `cwnd`.
  /// The caller still applies the path MTU and queue space.
  pub burst_byte_max: u32,
}

impl Encode for SendDecision {
  fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
    w.bool(self.can_send)?;
    write_micro(w, self.pacing_delay)?;
    w.u64_be(self.cwnd)?;
    w.u64_be(self.inflight)?;
    w.u32_be(self.burst_byte_max)
  }
}

impl<'de> Decode<'de> for SendDecision {
  fn decode(r: &mut Reader<'de>) -> Result<Self> {
    Ok(Self {
      can_send: r.bool()?,
      pacing_delay: read_micro(r)?,
      cwnd: r.u64_be()?,
      inflight: r.u64_be()?,
      burst_byte_max: r.u32_be()?,
    })
  }
}
