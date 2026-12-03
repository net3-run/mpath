use mpath_link::{AsyncLink, OwnedBuf, Result as LinkResult};

use super::{AeadCipher, ObfsLink, bad_obfs_err};
use crate::key::ObfsMode;

impl<L, B> ObfsLink<L, B>
where
  L: AsyncLink<B>,
  B: OwnedBuf,
{
  #[inline]
  pub(super) fn open_one<'a>(&self, pkt: &'a mut [u8]) -> Option<&'a mut [u8]> {
    let mut replay_guard = self.replay.as_ref().map(|table| table.borrow_mut());
    let expect_client = !self.dir_client;
    let guard = replay_guard.as_deref_mut().map(|rt| (expect_client, rt));
    match (self.mode, &self.aead) {
      (ObfsMode::Ihash, _) => self.key.open_in_place_with_guard(pkt, guard).ok(),
      (ObfsMode::Aes128Gcm, AeadCipher::Aes128(cipher)) => {
        self.key.open_gcm_in_place(cipher.as_ref(), pkt, guard).ok()
      }
      (ObfsMode::Aes256Gcm, AeadCipher::Aes256 { rx, .. }) => {
        self.key.open_aead256_in_place(rx, pkt, guard).ok()
      }
      (ObfsMode::Aegis128L, AeadCipher::Aegis128L) => {
        self.key.open_aegis_with_guard(pkt, guard).ok()
      }
      _ => None,
    }
  }

  /// Opens a single datagram or a `UDP_GRO` coalesced batch in `slice`, isolating
  /// any corrupted/replayed segment without discarding sibling segments.
  ///
  /// Returns `(len, out_seg, head)`, where `len` counts valid bytes from offset
  /// zero. A healthy run is left in place: `head` is the per-segment header
  /// offset and `out_seg` the wire stride, so no bytes move. Only a run that
  /// contains a corrupt segment is compacted in a single lazy pass (`head == 0`)
  /// with zero heap allocation.
  #[inline]
  pub(super) fn open_pkt_in_place(
    &self,
    slice: &mut [u8],
    gso_seg: u16,
  ) -> Option<(usize, u16, u16)> {
    let hdr_len = self.hdr_len();
    let wire_len = slice.len();
    let seg_len = usize::from(gso_seg);
    if seg_len > 0 && wire_len > seg_len {
      if seg_len <= hdr_len {
        return None;
      }
      let plain_seg = seg_len - hdr_len;
      let mut good_cnt = 0usize;
      let mut compacted = false;
      let mut out_off = 0usize;
      let mut start = 0usize;
      while start < wire_len {
        let end = (start + seg_len).min(wire_len);
        let plain_len = self.open_one(&mut slice[start..end]).map(|p| p.len());
        let Some(plain_len) = plain_len else {
          if !compacted {
            // First corrupt segment: compact the already-authenticated prefix once
            // so healthy runs pay zero byte movement and zero heap allocation.
            for idx in 0..good_cnt {
              let src = idx * seg_len + hdr_len;
              slice.copy_within(src..src + plain_seg, out_off);
              out_off += plain_seg;
            }
            compacted = true;
          }
          start = end;
          continue;
        };
        if compacted {
          slice.copy_within(start + hdr_len..start + hdr_len + plain_len, out_off);
          out_off += plain_len;
        }
        good_cnt += 1;
        start = end;
      }
      if good_cnt == 0 {
        return None;
      }
      if !compacted {
        return Some((wire_len, gso_seg, u16::try_from(hdr_len).unwrap_or(0)));
      }
      let out_seg = if good_cnt > 1 && out_off > plain_seg {
        u16::try_from(plain_seg).unwrap_or(u16::MAX)
      } else {
        0
      };
      Some((out_off, out_seg, 0))
    } else {
      let plain_len = self.open_one(slice)?.len();
      Some((hdr_len + plain_len, 0, u16::try_from(hdr_len).unwrap_or(0)))
    }
  }

  /// Opens one wire datagram and returns `(len, out_seg, head)`.
  #[inline]
  pub(super) fn open_plain(
    &self,
    buf: &mut [u8],
    wire_len: usize,
    gso_seg: u16,
  ) -> LinkResult<(usize, u16, u16)> {
    if wire_len > buf.len() {
      return Err(bad_obfs_err());
    }
    self
      .open_pkt_in_place(&mut buf[..wire_len], gso_seg)
      .ok_or_else(bad_obfs_err)
  }
}
