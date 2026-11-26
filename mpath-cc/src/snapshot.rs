use std::time::Duration;

use mpath_codec::{Decode, Encode, Reader, Result, Writer};

use crate::{
  mode::CongestionMode,
  state::CongestionState,
  time::{read_micro, write_micro},
};

/// Observable controller state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CongestionSnapshot {
  pub mode: CongestionMode,
  pub cwnd: u64,
  pub ssthresh: u64,
  pub srtt: Duration,
  pub min_rtt: Duration,
  pub inflight: u64,
  pub pacing_rate: u64,
  pub queue_delay: Duration,
  pub loss_ppm: u32,
  pub state: CongestionState,
}

impl Encode for CongestionSnapshot {
  fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
    self.mode.encode(w)?;
    w.u64_be(self.cwnd)?;
    w.u64_be(self.ssthresh)?;
    write_micro(w, self.srtt)?;
    write_micro(w, self.min_rtt)?;
    w.u64_be(self.inflight)?;
    w.u64_be(self.pacing_rate)?;
    write_micro(w, self.queue_delay)?;
    w.u32_be(self.loss_ppm)?;
    self.state.encode(w)
  }
}

impl<'de> Decode<'de> for CongestionSnapshot {
  fn decode(r: &mut Reader<'de>) -> Result<Self> {
    Ok(Self {
      mode: CongestionMode::decode(r)?,
      cwnd: r.u64_be()?,
      ssthresh: r.u64_be()?,
      srtt: read_micro(r)?,
      min_rtt: read_micro(r)?,
      inflight: r.u64_be()?,
      pacing_rate: r.u64_be()?,
      queue_delay: read_micro(r)?,
      loss_ppm: r.u32_be()?,
      state: CongestionState::decode(r)?,
    })
  }
}
