use mpath_codec::{Reader, Writer};

use crate::error::{Error, Result};

/// Path challenge token; a matched `PathProbeAck` promotes the path to
/// `Active` and may confirm a larger MTU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PathProbe {
  pub token: u64,
  /// Trailing zero padding used to probe a bigger datagram size.
  pub pad_len: u16,
}

impl PathProbe {
  pub fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
    w.u64_be(self.token)?;
    w.u16_be(self.pad_len)?;
    let pad = [0u8; 64];
    let mut rest = usize::from(self.pad_len);
    while rest > 0 {
      let take = rest.min(pad.len());
      w.buf(&pad[..take])?;
      rest -= take;
    }
    Ok(())
  }

  pub fn decode(r: &mut Reader<'_>) -> Result<Self> {
    let token = r.u64_be()?;
    let pad_len = r.u16_be()?;
    r.skip(usize::from(pad_len)).map_err(|_| Error::Frame)?;
    Ok(Self { token, pad_len })
  }
}

/// Retires one wire seq on the peer path identified by `slot`: the receiver
/// stops expecting it and its cumulative `una` jumps over the hole. Emitted
/// when a lost packet was repaired cross-path under a fresh seq, so a per-path
/// `una` can never wedge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SkipSeq {
  pub slot: u8,
  pub seq: u32,
}

impl SkipSeq {
  pub fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
    w.u8(self.slot)?;
    w.u32_be(self.seq)?;
    Ok(())
  }

  pub fn decode(r: &mut Reader<'_>) -> Result<Self> {
    Ok(Self {
      slot: r.u8()?,
      seq: r.u32_be()?,
    })
  }
}

/// Numeric close reason; the protocol never ships error strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum CloseReason {
  Normal = 0,
  Timeout = 1,
  Busy = 2,
  Protocol = 3,
  Refused = 4,
  Version = 5,
  Conv = 6,
  Shutdown = 7,
}

impl CloseReason {
  #[must_use]
  #[inline]
  pub const fn from_u8(v: u8) -> Option<Self> {
    match v {
      0 => Some(Self::Normal),
      1 => Some(Self::Timeout),
      2 => Some(Self::Busy),
      3 => Some(Self::Protocol),
      4 => Some(Self::Refused),
      5 => Some(Self::Version),
      6 => Some(Self::Conv),
      7 => Some(Self::Shutdown),
      _ => None,
    }
  }

  #[must_use]
  #[inline]
  pub const fn to_u8(self) -> u8 {
    self as u8
  }
}
