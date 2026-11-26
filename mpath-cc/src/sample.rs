use std::time::{Duration, Instant};

use mpath_codec::{Decode, Encode, Reader, Result, Writer};

use crate::time::{read_instant, read_micro, write_instant, write_micro};

/// One acknowledgement delivered for a path.
///
/// The wire form keeps both instants on the local monotonic time line, which
/// makes a sample decode meaningfully inside the encoding process only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AckSample {
  pub now: Instant,
  pub pkt_num: u64,
  pub acked_byte: u32,
  pub rtt: Duration,
  /// Peer-reported acknowledgement delay, excluded from queueing delay.
  pub ack_delay: Duration,
  /// Total bytes delivered on the path when this ACK arrived.
  pub delivered: u64,
  pub delivered_time: Instant,
}

/// One loss or timeout event reported for a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LossSample {
  pub now: Instant,
  pub pkt_num: u64,
  pub lost_byte: u32,
  /// Set when the loss burst is not repaired by a single recovery round.
  pub persistent: bool,
}

impl Encode for AckSample {
  fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
    write_instant(w, self.now)?;
    w.u64_be(self.pkt_num)?;
    w.u32_be(self.acked_byte)?;
    write_micro(w, self.rtt)?;
    write_micro(w, self.ack_delay)?;
    w.u64_be(self.delivered)?;
    write_instant(w, self.delivered_time)
  }
}

impl<'de> Decode<'de> for AckSample {
  fn decode(r: &mut Reader<'de>) -> Result<Self> {
    Ok(Self {
      now: read_instant(r)?,
      pkt_num: r.u64_be()?,
      acked_byte: r.u32_be()?,
      rtt: read_micro(r)?,
      ack_delay: read_micro(r)?,
      delivered: r.u64_be()?,
      delivered_time: read_instant(r)?,
    })
  }
}

impl Encode for LossSample {
  fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
    write_instant(w, self.now)?;
    w.u64_be(self.pkt_num)?;
    w.u32_be(self.lost_byte)?;
    w.bool(self.persistent)
  }
}

impl<'de> Decode<'de> for LossSample {
  fn decode(r: &mut Reader<'de>) -> Result<Self> {
    Ok(Self {
      now: read_instant(r)?,
      pkt_num: r.u64_be()?,
      lost_byte: r.u32_be()?,
      persistent: r.bool()?,
    })
  }
}
