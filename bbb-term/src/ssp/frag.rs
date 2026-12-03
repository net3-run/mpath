use std::borrow::Cow;

use super::{FRAG_HDR_LEN, FRAG_SLOT_CNT, MAX_FRAG_CNT, MAX_PAYLOAD_BYTES};
use crate::error::{Error, Result};

/// One partially reassembled frame.
#[derive(Default)]
struct FragSlot {
  frame_num: u64,
  frag_cnt: u16,
  part_li: Vec<Option<Vec<u8>>>,
  got_cnt: u16,
  total_bytes: usize,
}

impl FragSlot {
  fn start(&mut self, frame_num: u64, frag_cnt: u16) {
    self.frame_num = frame_num;
    self.frag_cnt = frag_cnt;
    self.got_cnt = 0;
    self.total_bytes = 0;
    // Allocated lazily on the first fragment of this slot, and bounded by `MAX_FRAG_CNT`, so a
    // forged header cannot amplify a 12-byte datagram into a large allocation.
    self.part_li.clear();
    self.part_li.resize(usize::from(frag_cnt), None);
  }

  fn clear(&mut self) {
    self.frame_num = 0;
    self.frag_cnt = 0;
    self.got_cnt = 0;
    self.total_bytes = 0;
    self.part_li.clear();
  }
}

/// Fragment reassembler with zero-copy pass-through for single-fragment frames (~95% of traffic).
///
/// Frames arrive interleaved when several paths carry the session, so a small set of slots keeps
/// a late fragment of frame `N` from being discarded by an early fragment of frame `N+1`.
#[derive(Default)]
pub(super) struct FragAssembler {
  slot_li: [FragSlot; FRAG_SLOT_CNT],
}

impl FragAssembler {
  pub(super) fn push<'a>(
    &mut self,
    pkt: &'a [u8],
    has_synced: bool,
    applied_num: u64,
  ) -> Result<Option<Cow<'a, [u8]>>> {
    if pkt.len() < FRAG_HDR_LEN {
      return Err(Error::InvalidFrame);
    }
    let frame_num = u64::from_be_bytes(pkt[..8].try_into().map_err(|_| Error::InvalidFrame)?);
    let frag_idx = u16::from_be_bytes(pkt[8..10].try_into().map_err(|_| Error::InvalidFrame)?);
    let frag_cnt = u16::from_be_bytes(pkt[10..12].try_into().map_err(|_| Error::InvalidFrame)?);
    if frag_cnt == 0 || frag_idx >= frag_cnt || frag_cnt > MAX_FRAG_CNT {
      return Err(Error::InvalidFrame);
    }
    if has_synced && frame_num <= applied_num {
      return Ok(None);
    }
    if frag_cnt == 1 && frag_idx == 0 {
      return Ok(Some(Cow::Borrowed(&pkt[FRAG_HDR_LEN..])));
    }

    let slot_idx = match self
      .slot_li
      .iter()
      .position(|s| s.frag_cnt > 0 && s.frame_num == frame_num)
    {
      Some(idx) => {
        if self.slot_li[idx].frag_cnt != frag_cnt {
          return Err(Error::InvalidFrame);
        }
        idx
      }
      None => {
        let idx = match self.slot_li.iter().position(|s| s.frag_cnt == 0) {
          Some(idx) => idx,
          // All slots are busy: drop the oldest frame rather than the newest one.
          None => (0..FRAG_SLOT_CNT)
            .min_by_key(|&i| self.slot_li[i].frame_num)
            .unwrap_or(0),
        };
        self.slot_li[idx].start(frame_num, frag_cnt);
        idx
      }
    };

    let slot = &mut self.slot_li[slot_idx];
    let pos = usize::from(frag_idx);
    if slot.part_li[pos].is_none() {
      let chunk = &pkt[FRAG_HDR_LEN..];
      let next_total = slot.total_bytes.saturating_add(chunk.len());
      if next_total > MAX_PAYLOAD_BYTES {
        slot.clear();
        return Err(Error::InvalidFrame);
      }
      slot.total_bytes = next_total;
      slot.part_li[pos] = Some(chunk.to_vec());
      slot.got_cnt += 1;
    }
    if slot.got_cnt < slot.frag_cnt {
      return Ok(None);
    }
    let mut out = Vec::with_capacity(slot.total_bytes);
    for chunk in slot.part_li.drain(..).flatten() {
      out.extend_from_slice(&chunk);
    }
    slot.clear();
    Ok(Some(Cow::Owned(out)))
  }
}
