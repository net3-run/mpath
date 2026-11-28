use std::iter::from_fn;

use mpath_codec::{Decode, Encode, Reader, Writer};

use crate::{
  error::{Error, Result},
  wire::varint::{VARINT_MAX, decode_varint, encode_varint, varint_len},
};

/// SACK ranges carried in one ack. Sized to keep a fully-sacked window
/// reportable even while the receiver's `una` waits on a cross-path repair.
pub const SACK_MAX: usize = 250;
/// Explicit missing-seq NACK entries carried in one ack.
pub const NACK_MAX: usize = 8;
/// Target slot sentinel meaning the ACK describes the path it arrives on.
pub const SLOT_SELF: u8 = 0xFF;

const ACK_FLAG_SACK: u8 = 1 << 0;
const ACK_FLAG_NACK: u8 = 1 << 1;
const ACK_FLAG_GAP: u8 = 1 << 2;
const ACK_FLAG_TARGET: u8 = 1 << 3;
const ACK_FLAG_WND: u8 = 1 << 4;
const ACK_FLAG_ECN: u8 = 1 << 5;
const ACK_FLAG_FEC: u8 = 1 << 6;
const ACK_FLAG_KNOWN: u8 = ACK_FLAG_SACK
  | ACK_FLAG_NACK
  | ACK_FLAG_GAP
  | ACK_FLAG_TARGET
  | ACK_FLAG_WND
  | ACK_FLAG_ECN
  | ACK_FLAG_FEC;

/// Contiguous out-of-order confirmation `[start, start + len)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SackRange {
  pub start: u32,
  pub len: u16,
}

/// Path-level acknowledgement: cumulative `una` over the per-path wire seq
/// space, selective-ack ranges, an explicit missing list (the receiver pushes
/// NACKs the moment a hole exists), receive dwell delay, and window credit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AckFrame {
  /// Next expected `pkt_seq`; every seq below it is confirmed.
  pub una: u32,
  pub sack_li: Vec<SackRange>,
  pub nack_li: [u32; NACK_MAX],
  pub nack_cnt: u8,
  /// Receive-side dwell time excluded from RTT samples.
  pub ack_delay_us: u32,
  /// Receiver byte-window credit currently available.
  pub wnd_bytes: u64,
  /// Sender `path_slot` this ACK describes ([`SLOT_SELF`] = receiving path).
  pub target_slot: u8,
  /// 64-bit SNACK gap bitmap relative to `una`: bit `k` marks `una + k` missing.
  pub gap_bitmap: u64,
  /// Cumulative ECT(0) datagrams received on the acked path (RFC 9000 ACK_ECN).
  pub ect0_cnt: u64,
  /// Cumulative ECT(1) datagrams received on the acked path.
  pub ect1_cnt: u64,
  /// Cumulative CE datagrams received on the acked path.
  pub ce_cnt: u64,
  /// Cumulative data packets whose wire hole was repaired by forward error
  /// correction on the acked path. Drives the sender's adaptive parity ratio.
  pub fec_recovered_cnt: u64,
}

impl AckFrame {
  #[must_use]
  pub const fn new(una: u32, ack_delay_us: u32) -> Self {
    Self {
      una,
      sack_li: Vec::new(),
      nack_li: [0; NACK_MAX],
      nack_cnt: 0,
      ack_delay_us,
      wnd_bytes: 0,
      target_slot: SLOT_SELF,
      gap_bitmap: 0,
      ect0_cnt: 0,
      ect1_cnt: 0,
      ce_cnt: 0,
      fec_recovered_cnt: 0,
    }
  }

  /// Resets metadata and active counts in place without zeroing unused SACK/NACK tail storage.
  #[inline]
  pub fn reset(&mut self, una: u32, ack_delay_us: u32) {
    self.una = una;
    self.sack_li.clear();
    self.nack_cnt = 0;
    self.ack_delay_us = ack_delay_us;
    self.wnd_bytes = 0;
    self.target_slot = SLOT_SELF;
    self.gap_bitmap = 0;
    self.ect0_cnt = 0;
    self.ect1_cnt = 0;
    self.ce_cnt = 0;
    self.fec_recovered_cnt = 0;
  }

  /// True when any ECN counter is non-zero and must be carried on the wire.
  #[must_use]
  #[inline]
  pub const fn has_ecn(&self) -> bool {
    self.ect0_cnt != 0 || self.ect1_cnt != 0 || self.ce_cnt != 0
  }

  /// True when the recovered-parity counter must be carried on the wire.
  #[must_use]
  #[inline]
  pub const fn has_fec(&self) -> bool {
    self.fec_recovered_cnt != 0
  }

  /// Appends one SACK range; silently drops overflow.
  pub fn push_sack(&mut self, start: u32, len: u16) {
    if self.sack_li.len() < SACK_MAX {
      self.sack_li.push(SackRange { start, len });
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
    let sack_cnt = self.sack_li.len();
    let nack_cnt = usize::from(self.nack_cnt);
    if sack_cnt > SACK_MAX || nack_cnt > NACK_MAX {
      return Err(Error::Frame);
    }
    let mut flags = 0u8;
    if sack_cnt > 0 {
      flags |= ACK_FLAG_SACK;
    }
    if nack_cnt > 0 {
      flags |= ACK_FLAG_NACK;
    }
    if self.gap_bitmap != 0 {
      flags |= ACK_FLAG_GAP;
    }
    if self.target_slot != SLOT_SELF {
      flags |= ACK_FLAG_TARGET;
    }
    if self.wnd_bytes != 0 {
      flags |= ACK_FLAG_WND;
    }
    if self.has_ecn() {
      flags |= ACK_FLAG_ECN;
    }
    if self.has_fec() {
      flags |= ACK_FLAG_FEC;
    }
    w.u8(flags)?;
    w.u32_be(self.una)?;
    encode_varint(w, u64::from(self.ack_delay_us))?;
    if (flags & ACK_FLAG_ECN) != 0 {
      encode_varint(w, self.ect0_cnt)?;
      encode_varint(w, self.ect1_cnt)?;
      encode_varint(w, self.ce_cnt)?;
    }
    if (flags & ACK_FLAG_FEC) != 0 {
      encode_varint(w, self.fec_recovered_cnt)?;
    }
    if (flags & ACK_FLAG_WND) != 0 {
      encode_varint(w, self.wnd_bytes.min(VARINT_MAX))?;
    }
    if (flags & ACK_FLAG_TARGET) != 0 {
      w.u8(self.target_slot)?;
    }
    if (flags & ACK_FLAG_GAP) != 0 {
      w.u64_be(self.gap_bitmap)?;
    }
    if (flags & ACK_FLAG_SACK) != 0 {
      w.u8(u8::try_from(sack_cnt).map_err(|_| Error::Frame)?)?;
      let mut cursor = self.una;
      for range in &self.sack_li {
        let gap = range.start.wrapping_sub(cursor);
        encode_varint(w, u64::from(gap))?;
        encode_varint(w, u64::from(range.len))?;
        cursor = range.start.wrapping_add(u32::from(range.len));
      }
    }
    if (flags & ACK_FLAG_NACK) != 0 {
      w.u8(self.nack_cnt)?;
      for seq in &self.nack_li[..nack_cnt] {
        w.u32_be(*seq)?;
      }
    }
    Ok(())
  }

  /// Exact encoded size excluding the packet header and frame tag.
  #[must_use]
  pub fn encoded_len(&self) -> usize {
    let sack_cnt = self.sack_li.len().min(SACK_MAX);
    let nack_cnt = usize::from(self.nack_cnt.min(NACK_MAX as u8));
    let mut len = 1 + 4 + varint_len(u64::from(self.ack_delay_us));
    if self.has_ecn() {
      len += varint_len(self.ect0_cnt) + varint_len(self.ect1_cnt) + varint_len(self.ce_cnt);
    }
    if self.has_fec() {
      len += varint_len(self.fec_recovered_cnt);
    }
    if self.wnd_bytes != 0 {
      len += varint_len(self.wnd_bytes.min(VARINT_MAX));
    }
    if self.target_slot != SLOT_SELF {
      len += 1;
    }
    if self.gap_bitmap != 0 {
      len += 8;
    }
    if sack_cnt > 0 {
      len += 1;
      let mut cursor = self.una;
      for range in &self.sack_li {
        let gap = range.start.wrapping_sub(cursor);
        len += varint_len(u64::from(gap)) + varint_len(u64::from(range.len));
        cursor = range.start.wrapping_add(u32::from(range.len));
      }
    }
    if nack_cnt > 0 {
      len += 1 + nack_cnt * 4;
    }
    len
  }

  /// Drops trailing SACK ranges until the frame fits `budget` body bytes.
  /// Returns false only when even a zero-SACK ACK cannot fit.
  pub fn trim_sack_to_fit(&mut self, budget: usize) -> bool {
    let mut len = 1 + 4 + varint_len(u64::from(self.ack_delay_us));
    if self.has_ecn() {
      len += varint_len(self.ect0_cnt) + varint_len(self.ect1_cnt) + varint_len(self.ce_cnt);
    }
    if self.has_fec() {
      len += varint_len(self.fec_recovered_cnt);
    }
    if self.wnd_bytes != 0 {
      len += varint_len(self.wnd_bytes.min(VARINT_MAX));
    }
    if self.target_slot != SLOT_SELF {
      len += 1;
    }
    if self.gap_bitmap != 0 {
      len += 8;
    }
    if len > budget {
      self.sack_li.clear();
      return false;
    }
    let mut keep = 0;
    let mut cursor = self.una;
    for range in &self.sack_li {
      let gap = range.start.wrapping_sub(cursor);
      let cost = varint_len(u64::from(gap)) + varint_len(u64::from(range.len));
      let with_range = if keep == 0 {
        len + 1 + cost
      } else {
        len + cost
      };
      if with_range > budget {
        break;
      }
      len = with_range;
      cursor = range.start.wrapping_add(u32::from(range.len));
      keep += 1;
    }
    self.sack_li.truncate(keep);
    true
  }

  /// Decodes an ACK frame into an existing scratch instance without re-zeroing array storage.
  pub fn decode_into(&mut self, r: &mut Reader<'_>) -> Result<()> {
    let flags = r.u8()?;
    if (flags & !ACK_FLAG_KNOWN) != 0 {
      return Err(Error::Frame);
    }
    let una = r.u32_be()?;
    let ack_delay_us = u32::try_from(decode_varint(r)?).map_err(|_| Error::Frame)?;
    self.reset(una, ack_delay_us);
    if (flags & ACK_FLAG_ECN) != 0 {
      self.ect0_cnt = decode_varint(r)?;
      self.ect1_cnt = decode_varint(r)?;
      self.ce_cnt = decode_varint(r)?;
    }
    if (flags & ACK_FLAG_FEC) != 0 {
      self.fec_recovered_cnt = decode_varint(r)?;
    }
    if (flags & ACK_FLAG_WND) != 0 {
      self.wnd_bytes = decode_varint(r)?;
    }
    if (flags & ACK_FLAG_TARGET) != 0 {
      self.target_slot = r.u8()?;
    }
    if (flags & ACK_FLAG_GAP) != 0 {
      self.gap_bitmap = r.u64_be()?;
    }
    if (flags & ACK_FLAG_SACK) != 0 {
      let sack_cnt = usize::from(r.u8()?);
      if sack_cnt == 0 || sack_cnt > SACK_MAX {
        return Err(Error::Frame);
      }
      let mut cursor = una;
      for _ in 0..sack_cnt {
        let gap = u32::try_from(decode_varint(r)?).map_err(|_| Error::Frame)?;
        let len = u16::try_from(decode_varint(r)?).map_err(|_| Error::Frame)?;
        let start = cursor.wrapping_add(gap);
        self.push_sack(start, len);
        cursor = start.wrapping_add(u32::from(len));
      }
    }
    if (flags & ACK_FLAG_NACK) != 0 {
      let nack_cnt = usize::from(r.u8()?);
      if nack_cnt == 0 || nack_cnt > NACK_MAX {
        return Err(Error::Frame);
      }
      for _ in 0..nack_cnt {
        self.push_nack(r.u32_be()?);
      }
    }
    Ok(())
  }

  pub fn decode(r: &mut Reader<'_>) -> Result<Self> {
    let mut frame = Self::new(0, 0);
    frame.decode_into(r)?;
    Ok(frame)
  }
}

impl Default for AckFrame {
  fn default() -> Self {
    Self::new(0, 0)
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
