use std::iter::from_fn;

use mpath_codec::{Decode, Encode, Reader, Writer};

use crate::error::{Error, Result};

/// SACK ranges carried in one ack. Sized to keep a fully-sacked window
/// reportable even while the receiver's `una` waits on a cross-path repair.
pub const SACK_MAX: usize = 64;
/// Explicit missing-seq NACK entries carried in one ack.
pub const NACK_MAX: usize = 8;
/// Target slot sentinel meaning the ACK describes the path it arrives on.
pub const SLOT_SELF: u8 = 0xFF;

/// Contiguous out-of-order confirmation `[start, start + len)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SackRange {
  pub start: u32,
  pub len: u16,
}

/// Path-level acknowledgement: cumulative `una` over the per-path wire seq
/// space, selective-ack ranges, an explicit missing list (the receiver pushes
/// NACKs the moment a hole exists), an RTT timestamp echo plus receiver-side
/// delivery rate and window credit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AckFrame {
  /// Next expected `pkt_seq`; every seq below it is confirmed.
  pub una: u32,
  pub sack_li: [SackRange; SACK_MAX],
  pub sack_cnt: u8,
  pub nack_li: [u32; NACK_MAX],
  pub nack_cnt: u8,
  /// `ts_us` of the received packet this ack responds to.
  pub ts_echo_us: u32,
  /// Receive-side dwell time excluded from RTT samples.
  pub ack_delay_us: u32,
  /// Receiver-side application delivery rate, bytes per second.
  pub recv_rate_bps: u64,
  /// Receiver byte-window credit currently available.
  pub wnd_bytes: u64,
  /// Sender `path_slot` this ACK describes ([`SLOT_SELF`] = receiving path).
  pub target_slot: u8,
  /// 64-bit SNACK gap bitmap relative to `una`: bit `k` marks `una + k` missing.
  pub gap_bitmap: u64,
}

impl AckFrame {
  #[must_use]
  pub const fn new(una: u32, ts_echo_us: u32, ack_delay_us: u32) -> Self {
    Self {
      una,
      sack_li: [SackRange { start: 0, len: 0 }; SACK_MAX],
      sack_cnt: 0,
      nack_li: [0; NACK_MAX],
      nack_cnt: 0,
      ts_echo_us,
      ack_delay_us,
      recv_rate_bps: 0,
      wnd_bytes: 0,
      target_slot: SLOT_SELF,
      gap_bitmap: 0,
    }
  }

  /// Resets metadata and active counts in place without zeroing unused SACK/NACK tail storage.
  #[inline]
  pub fn reset(&mut self, una: u32, ts_echo_us: u32, ack_delay_us: u32) {
    self.una = una;
    self.sack_cnt = 0;
    self.nack_cnt = 0;
    self.ts_echo_us = ts_echo_us;
    self.ack_delay_us = ack_delay_us;
    self.recv_rate_bps = 0;
    self.wnd_bytes = 0;
    self.target_slot = SLOT_SELF;
    self.gap_bitmap = 0;
  }

  /// Appends one SACK range; silently drops overflow.
  pub fn push_sack(&mut self, start: u32, len: u16) {
    if self.sack_cnt < SACK_MAX as u8 {
      self.sack_li[self.sack_cnt as usize] = SackRange { start, len };
      self.sack_cnt += 1;
    }
  }

  /// Appends one missing seq; silently drops overflow.
  pub fn push_nack(&mut self, seq: u32) {
    if self.nack_cnt < NACK_MAX as u8 {
      self.nack_li[self.nack_cnt as usize] = seq;
      self.nack_cnt += 1;
    }
  }

  /// Marks `seq` in the 64-bit relative SNACK bitmap if it falls in `[una, una + 64)`.
  #[inline]
  pub const fn mark_gap(&mut self, seq: u32) -> bool {
    let delta = seq.wrapping_sub(self.una);
    if delta < 64 {
      self.gap_bitmap |= 1u64 << delta;
      true
    } else {
      false
    }
  }

  /// Yields all missing sequence numbers set in `gap_bitmap` in ascending bit order.
  #[inline]
  pub fn iter_gap(&self) -> impl Iterator<Item = u32> + '_ {
    let mut rem = self.gap_bitmap;
    let una = self.una;
    from_fn(move || {
      if rem == 0 {
        return None;
      }
      let bit = rem.trailing_zeros();
      rem &= rem - 1;
      Some(una.wrapping_add(bit))
    })
  }

  pub fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
    let sack_cnt = usize::from(self.sack_cnt);
    let nack_cnt = usize::from(self.nack_cnt);
    if sack_cnt > SACK_MAX || nack_cnt > NACK_MAX {
      return Err(Error::Frame);
    }
    w.u32_be(self.una)?;
    w.u8(self.sack_cnt)?;
    for range in &self.sack_li[..sack_cnt] {
      w.u32_be(range.start)?;
      w.u16_be(range.len)?;
    }
    w.u8(self.nack_cnt)?;
    for seq in &self.nack_li[..nack_cnt] {
      w.u32_be(*seq)?;
    }
    w.u32_be(self.ts_echo_us)?;
    w.u32_be(self.ack_delay_us)?;
    w.u64_be(self.recv_rate_bps)?;
    w.u64_be(self.wnd_bytes)?;
    w.u8(self.target_slot)?;
    w.u64_be(self.gap_bitmap)?;
    Ok(())
  }

  /// Decodes an ACK frame into an existing scratch instance without re-zeroing array storage.
  pub fn decode_into(&mut self, r: &mut Reader<'_>) -> Result<()> {
    let una = r.u32_be()?;
    self.reset(una, 0, 0);
    let sack_cnt = usize::from(r.u8()?);
    if sack_cnt > SACK_MAX {
      return Err(Error::Frame);
    }
    for _ in 0..sack_cnt {
      let start = r.u32_be()?;
      let len = r.u16_be()?;
      self.push_sack(start, len);
    }
    let nack_cnt = usize::from(r.u8()?);
    if nack_cnt > NACK_MAX {
      return Err(Error::Frame);
    }
    for _ in 0..nack_cnt {
      self.push_nack(r.u32_be()?);
    }
    self.ts_echo_us = r.u32_be()?;
    self.ack_delay_us = r.u32_be()?;
    self.recv_rate_bps = r.u64_be()?;
    self.wnd_bytes = r.u64_be()?;
    self.target_slot = r.u8()?;
    self.gap_bitmap = r.u64_be()?;
    Ok(())
  }

  pub fn decode(r: &mut Reader<'_>) -> Result<Self> {
    let mut frame = Self::new(0, 0, 0);
    frame.decode_into(r)?;
    Ok(frame)
  }
}

impl Encode for SackRange {
  fn encode(&self, w: &mut Writer<'_>) -> mpath_codec::Result<()> {
    w.u32_be(self.start)?;
    w.u16_be(self.len)
  }
}

impl<'de> Decode<'de> for SackRange {
  fn decode(r: &mut Reader<'de>) -> mpath_codec::Result<Self> {
    Ok(Self {
      start: r.u32_be()?,
      len: r.u16_be()?,
    })
  }
}
