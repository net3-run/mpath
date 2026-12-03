use bytes::BytesMut;
use mpath_link::{
  AsyncLink, Error as LinkError, LinkAddr, LinkMeta, OwnedBuf, Result as LinkResult, RxMeta,
};

use super::{MAX_GSO_SLICE, MAX_MMSG_BATCH, MMSG_BAD_RETRY_MAX, ObfsLink, bad_obfs_err};
use crate::key::OBFS_AEAD_HDR_LEN;

impl<L, B> AsyncLink<B> for ObfsLink<L, B>
where
  L: AsyncLink<B>,
  B: OwnedBuf,
{
  fn meta(&self) -> &LinkMeta {
    &self.meta
  }

  #[inline]
  fn tx_headroom(&self) -> usize {
    self.inner.tx_headroom() + self.hdr_len()
  }

  #[inline]
  fn seal_tx_buf(&self, buf: &mut B) -> LinkResult<()> {
    if self.is_nonce_exhausted() {
      return Err(LinkError::NonceExhausted);
    }
    let plain_len = buf.len();
    let hdr_len = self.hdr_len();
    if !buf.unadvance(hdr_len) {
      let total = hdr_len
        .checked_add(plain_len)
        .ok_or(LinkError::MsgTooLarge {
          max: buf.capacity(),
          got: usize::MAX,
        })?;
      if !buf.ensure_cap(total) {
        return Err(LinkError::MsgTooLarge {
          max: buf.capacity(),
          got: total,
        });
      }
      let zero_hdr = [0u8; OBFS_AEAD_HDR_LEN];
      if !buf.prepend(&zero_hdr[..hdr_len]) {
        return Err(LinkError::MsgTooLarge {
          max: buf.capacity(),
          got: total,
        });
      }
    }
    let _ = self.seal_in_place_buf(buf.as_mut_slice(), plain_len)?;
    self.inner.seal_tx_buf(buf)
  }

  async fn send_prepared_to(&self, dst: &LinkAddr, buf: B) -> (LinkResult<usize>, B) {
    let hdr_len = self.hdr_len();
    let (res, returned) = self.inner.send_prepared_to(dst, buf).await;
    (res.map(|n| n.saturating_sub(hdr_len)), returned)
  }

  #[inline]
  fn try_send_prepared_to(&self, dst: &LinkAddr, buf: &[u8]) -> Option<LinkResult<usize>> {
    let hdr_len = self.hdr_len();
    self
      .inner
      .try_send_prepared_to(dst, buf)
      .map(|res| res.map(|n| n.saturating_sub(hdr_len)))
  }

  #[inline]
  fn try_send_prepared_gso(
    &self,
    dst: &LinkAddr,
    seg_li: &[&[u8]],
    seg_len: u16,
  ) -> Option<LinkResult<usize>> {
    self.inner.try_send_prepared_gso(dst, seg_li, seg_len)
  }

  #[inline]
  fn try_send_prepared_mmsg(&self, dst: &LinkAddr, pkt_li: &[&[u8]]) -> Option<LinkResult<usize>> {
    self.inner.try_send_prepared_mmsg(dst, pkt_li)
  }

  async fn send_to(&self, dst: &LinkAddr, mut buf: B) -> (LinkResult<usize>, B) {
    if let Err(err) = self.seal_tx_buf(&mut buf) {
      return (Err(err), buf);
    }
    self.send_prepared_to(dst, buf).await
  }

  async fn recv_from(&self, buf: B) -> (LinkResult<(usize, LinkAddr)>, B) {
    let (res, mut buf) = self.inner.recv_from(buf).await;
    match res {
      Ok((wire_len, src)) => match self.open_plain(buf.as_mut_slice(), wire_len, 0) {
        Ok((len, _seg, head)) => {
          let head = usize::from(head);
          // `recv_from` has no metadata channel, so reclaim the header through
          // the buffer's O(1) front cursor instead of a memmove.
          if head > 0 {
            buf.advance(head);
          }
          buf.truncate(len.saturating_sub(head));
          (Ok((len.saturating_sub(head), src)), buf)
        }
        Err(err) => (Err(err), buf),
      },
      Err(err) => (Err(err), buf),
    }
  }

  async fn recv_meta_from(&self, buf: B) -> (LinkResult<RxMeta>, B) {
    let (res, mut buf) = self.inner.recv_meta_from(buf).await;
    match res {
      Ok(mut meta) => match self.open_plain(buf.as_mut_slice(), meta.len, meta.gso_seg) {
        Ok((len, plain_seg, head)) => {
          buf.truncate(len);
          meta.len = len;
          meta.gso_seg = plain_seg;
          meta.head = head;
          (Ok(meta), buf)
        }
        Err(err) => (Err(err), buf),
      },
      Err(err) => (Err(err), buf),
    }
  }

  async fn recv_meta_bytes(&self, buf: BytesMut) -> (LinkResult<RxMeta>, BytesMut) {
    let (res, mut buf) = self.inner.recv_meta_bytes(buf).await;
    match res {
      Ok(mut meta) => match self.open_plain(buf.as_mut(), meta.len, meta.gso_seg) {
        Ok((len, plain_seg, head)) => {
          buf.truncate(len);
          meta.len = len;
          meta.gso_seg = plain_seg;
          meta.head = head;
          (Ok(meta), buf)
        }
        Err(err) => (Err(err), buf),
      },
      Err(err) => (Err(err), buf),
    }
  }

  fn try_send_to(&self, dst: &LinkAddr, buf: &[u8]) -> Option<LinkResult<usize>> {
    let hdr_len = self.hdr_len();
    let Some(total) = hdr_len.checked_add(buf.len()) else {
      return Some(Err(LinkError::MsgTooLarge {
        max: usize::MAX,
        got: usize::MAX,
      }));
    };
    let mut scratch = self.scratch.borrow_mut();
    if scratch.len() < total {
      scratch.resize(total, 0);
    }
    scratch[hdr_len..total].copy_from_slice(buf);
    if let Err(err) = self.seal_in_place_buf(&mut scratch[..total], buf.len()) {
      return Some(Err(err));
    }
    self
      .inner
      .try_send_to(dst, &scratch[..total])
      .map(|res| res.map(|n| n.saturating_sub(hdr_len)))
  }

  fn try_recv_from(&self, buf: &mut [u8]) -> Option<LinkResult<(usize, LinkAddr)>> {
    let hdr_len = self.hdr_len();
    let res = self.inner.try_recv_from(buf)?;
    Some(res.and_then(|(wire_len, src)| {
      if wire_len > buf.len() {
        return Err(bad_obfs_err());
      }
      let plain_len = self
        .open_one(&mut buf[..wire_len])
        .ok_or_else(bad_obfs_err)?
        .len();
      buf.copy_within(hdr_len..hdr_len + plain_len, 0);
      Ok((plain_len, src))
    }))
  }

  fn try_send_gso_vectored(
    &self,
    dst: &LinkAddr,
    seg_li: &[&[u8]],
    seg_len: u16,
  ) -> Option<LinkResult<usize>> {
    if !self.inner.gso_enabled()
      || seg_li.is_empty()
      || seg_li.len() > MAX_GSO_SLICE
      || seg_len == 0
    {
      return None;
    }
    let Some(wire_seg_u16) = seg_len.checked_add(self.hdr_len() as u16) else {
      return Some(Err(LinkError::SegLen));
    };
    let mut scratch = self.scratch.borrow_mut();
    let mut slice_li: [&[u8]; MAX_GSO_SLICE] = [&[]; MAX_GSO_SLICE];
    if let Err(err) = self.seal_batch_into(seg_li, &mut scratch, &mut slice_li) {
      return Some(Err(err));
    }
    self
      .inner
      .try_send_gso_vectored(dst, &slice_li[..seg_li.len()], wire_seg_u16)
  }

  fn try_send_mmsg(&self, dst: &LinkAddr, pkt_li: &[&[u8]]) -> Option<LinkResult<usize>> {
    if pkt_li.is_empty() || pkt_li.len() > MAX_MMSG_BATCH {
      return None;
    }
    let mut scratch = self.scratch.borrow_mut();
    let mut slice_li: [&[u8]; MAX_MMSG_BATCH] = [&[]; MAX_MMSG_BATCH];
    if let Err(err) = self.seal_batch_into(pkt_li, &mut scratch, &mut slice_li) {
      return Some(Err(err));
    }
    self.inner.try_send_mmsg(dst, &slice_li[..pkt_li.len()])
  }

  fn try_recv_mmsg(
    &self,
    buf_li: &mut [&mut [u8]],
    out_li: &mut [RxMeta],
  ) -> Option<LinkResult<usize>> {
    for _ in 0..MMSG_BAD_RETRY_MAX {
      let cnt = match self.inner.try_recv_mmsg(buf_li, out_li)? {
        Ok(0) => return Some(Ok(0)),
        Ok(cnt) => cnt.min(out_li.len()),
        Err(err) => return Some(Err(err)),
      };
      let mut kept = 0usize;
      for idx in 0..cnt {
        let meta = out_li[idx];
        let slot = usize::from(meta.buf_idx);
        let wire_len = meta.len;
        if slot >= buf_li.len() || wire_len > buf_li[slot].len() {
          continue;
        }
        if let Some((len, out_seg, head)) =
          self.open_pkt_in_place(&mut buf_li[slot][..wire_len], meta.gso_seg)
        {
          // Leave the bytes where they are: the survivor keeps its inner
          // buffer slot (`buf_idx`) and names the plaintext offset (`head`).
          out_li[kept] = RxMeta {
            len,
            src: meta.src,
            gso_seg: out_seg,
            ecn: meta.ecn,
            head,
            buf_idx: meta.buf_idx,
          };
          kept += 1;
        }
      }
      if kept > 0 {
        return Some(Ok(kept));
      }
    }
    Some(Ok(0))
  }

  fn gso_enabled(&self) -> bool {
    self.inner.gso_enabled()
  }
}
