//! Parity frame wire codec and fixed-block limits.

use bytes::Bytes;
use mpath_codec::{Reader, Writer, varint::quic_len};

use crate::error::{Error, Result};

/// Maximum data packets per fixed FEC block.
pub const FEC_MAX_DATA: usize = 16;
/// Maximum parity packets per fixed FEC block (`P0` and `P1`).
pub const FEC_MAX_PARITY: usize = 2;
/// Header overhead prepended inside each coded symbol (`orig_len: u16` BE).
pub(super) const SYM_LEN_HDR: usize = 2;

/// Parity packet emitted alongside a completed fixed-size data block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FecParityFrame {
  pub group_id: u32,
  pub parity_idx: u8,
  pub data_cnt: u8,
  pub seq_li: [u32; FEC_MAX_DATA],
  pub coded: Bytes,
}

impl FecParityFrame {
  /// Encoded wire size of this parity frame.
  #[must_use]
  pub fn encoded_len(&self) -> usize {
    let cnt = usize::from(self.data_cnt).min(FEC_MAX_DATA);
    let mut len = quic_len(u64::from(self.group_id)) + 2 + quic_len(self.coded.len() as u64);
    if cnt > 0 {
      len += quic_len(u64::from(self.seq_li[0]));
      for idx in 1..cnt {
        let delta = self.seq_li[idx].wrapping_sub(self.seq_li[idx - 1]);
        len += quic_len(u64::from(delta));
      }
    }
    len + self.coded.len()
  }

  /// Encode parity frame fields and coded payload into `w`.
  pub fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
    let cnt = usize::from(self.data_cnt);
    if cnt == 0 || cnt > FEC_MAX_DATA || usize::from(self.parity_idx) >= FEC_MAX_PARITY {
      return Err(Error::Frame);
    }
    w.quic_varint(u64::from(self.group_id))?;
    w.u8(self.parity_idx)?;
    w.u8(self.data_cnt)?;
    w.quic_varint(u64::from(self.seq_li[0]))?;
    for idx in 1..cnt {
      let delta = self.seq_li[idx].wrapping_sub(self.seq_li[idx - 1]);
      w.quic_varint(u64::from(delta))?;
    }
    w.quic_varint(self.coded.len() as u64)?;
    w.buf(&self.coded)?;
    Ok(())
  }

  /// Decode parity frame fields and copy coded slice from `r`.
  pub fn decode(r: &mut Reader<'_>) -> Result<Self> {
    let group_id = u32::try_from(r.quic_varint()?).map_err(|_| Error::Frame)?;
    let parity_idx = r.u8()?;
    let data_cnt = r.u8()?;
    let cnt = usize::from(data_cnt);
    if cnt == 0 || cnt > FEC_MAX_DATA || usize::from(parity_idx) >= FEC_MAX_PARITY {
      return Err(Error::Frame);
    }
    let mut seq_li = [0u32; FEC_MAX_DATA];
    seq_li[0] = u32::try_from(r.quic_varint()?).map_err(|_| Error::Frame)?;
    for idx in 1..cnt {
      let delta = u32::try_from(r.quic_varint()?).map_err(|_| Error::Frame)?;
      seq_li[idx] = seq_li[idx - 1].wrapping_add(delta);
    }
    let coded_len = usize::try_from(r.quic_varint()?).map_err(|_| Error::Frame)?;
    if coded_len < SYM_LEN_HDR {
      return Err(Error::Frame);
    }
    let coded = Bytes::copy_from_slice(r.take(coded_len)?);
    Ok(Self {
      group_id,
      parity_idx,
      data_cnt,
      seq_li,
      coded,
    })
  }
}

#[inline]
pub(super) fn write_sym_hdr(dst: &mut [u8], payload_len: usize) {
  let len_be = (payload_len as u16).to_be_bytes();
  dst[0] = len_be[0];
  dst[1] = len_be[1];
}

/// Extract the original frame slice from a recovered coded symbol buffer.
#[must_use]
#[inline]
pub fn decode_recovered_sym(sym: &[u8]) -> Option<&[u8]> {
  if sym.len() < SYM_LEN_HDR {
    return None;
  }
  let orig_len = usize::from(u16::from_be_bytes([sym[0], sym[1]]));
  let end = SYM_LEN_HDR.checked_add(orig_len)?;
  sym.get(SYM_LEN_HDR..end)
}
