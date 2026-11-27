use std::{
  cell::{Cell, RefCell},
  io::{Error as IoError, ErrorKind},
  marker::PhantomData,
};

use mpath_link::{
  AsyncLink, Error as LinkError, LinkAddr, LinkMeta, OwnedBuf, Result as LinkResult, RxMeta,
};

use crate::key::{OBFS_HDR_LEN, ObfsKey};

const MAX_GSO_SLICE: usize = 64;
const MAX_MMSG_BATCH: usize = 64;

fn bad_obfs_err() -> LinkError {
  LinkError::Io(IoError::new(
    ErrorKind::InvalidData,
    "obfuscation verification failed",
  ))
}

/// Zero-encryption `ihash` obfuscating wrapper over any [`AsyncLink<B>`].
pub struct ObfsLink<L, B> {
  inner: L,
  key: ObfsKey,
  dir_client: bool,
  tx_ctr: Cell<u64>,
  meta: LinkMeta,
  tx_scratch: RefCell<Vec<u8>>,
  gso_scratch: RefCell<Vec<u8>>,
  mmsg_scratch: RefCell<Vec<u8>>,
  _buf: PhantomData<fn() -> B>,
}

impl<L, B> ObfsLink<L, B>
where
  L: AsyncLink<B>,
  B: OwnedBuf,
{
  /// Wraps `inner` with per-session obfuscation `key` and direction flag `dir_client`.
  #[must_use]
  pub fn new(inner: L, key: ObfsKey, dir_client: bool) -> Self {
    let mut meta = *inner.meta();
    meta.mtu = meta.mtu.saturating_sub(OBFS_HDR_LEN as u16);
    Self {
      inner,
      key,
      dir_client,
      tx_ctr: Cell::new(0),
      meta,
      tx_scratch: RefCell::new(Vec::with_capacity(2048)),
      gso_scratch: RefCell::new(Vec::new()),
      mmsg_scratch: RefCell::new(Vec::new()),
      _buf: PhantomData,
    }
  }

  /// Reference to the underlying link.
  #[must_use]
  pub const fn inner(&self) -> &L {
    &self.inner
  }

  /// Session key used by this wrapper.
  #[must_use]
  pub const fn key(&self) -> &ObfsKey {
    &self.key
  }

  /// Unwraps the inner link.
  #[must_use]
  pub fn into_inner(self) -> L {
    self.inner
  }

  #[inline]
  fn next_ctr(&self) -> u64 {
    let ctr = self.tx_ctr.get();
    self.tx_ctr.set(ctr.wrapping_add(1));
    ctr
  }

  #[inline]
  fn open_buf(&self, buf: &mut B, wire_len: usize, gso_seg: u16) -> LinkResult<(usize, u16)> {
    let slice = buf.as_mut_slice();
    if wire_len > slice.len() {
      return Err(bad_obfs_err());
    }
    let seg_len = usize::from(gso_seg);
    if seg_len > 0 && wire_len > seg_len {
      if seg_len <= OBFS_HDR_LEN {
        return Err(bad_obfs_err());
      }
      let plain_seg = seg_len - OBFS_HDR_LEN;
      let mut out_off = 0usize;
      let mut in_off = 0usize;
      while in_off < wire_len {
        let end = (in_off + seg_len).min(wire_len);
        let plain_len = self
          .key
          .open_in_place(&mut slice[in_off..end])
          .map_err(|_| bad_obfs_err())?
          .len();
        slice.copy_within(
          in_off + OBFS_HDR_LEN..in_off + OBFS_HDR_LEN + plain_len,
          out_off,
        );
        out_off += plain_len;
        in_off = end;
      }
      buf.truncate(out_off);
      Ok((out_off, u16::try_from(plain_seg).unwrap_or(u16::MAX)))
    } else {
      let plain_len = self
        .key
        .open_shift(&mut slice[..wire_len])
        .map_err(|_| bad_obfs_err())?;
      buf.truncate(plain_len);
      Ok((plain_len, 0))
    }
  }
}

impl<L, B> AsyncLink<B> for ObfsLink<L, B>
where
  L: AsyncLink<B>,
  B: OwnedBuf,
{
  fn meta(&self) -> &LinkMeta {
    &self.meta
  }

  async fn send_to(&self, dst: &LinkAddr, mut buf: B) -> (LinkResult<usize>, B) {
    let plain_len = buf.len();
    let total = OBFS_HDR_LEN + plain_len;
    if !buf.ensure_cap(total) {
      return (
        Err(LinkError::MsgTooLarge {
          max: buf.capacity(),
          got: total,
        }),
        buf,
      );
    }
    let zero_hdr = [0u8; OBFS_HDR_LEN];
    buf.prepend(&zero_hdr);
    let ctr = self.next_ctr();
    if self
      .key
      .seal_in_place(self.dir_client, ctr, buf.as_mut_slice(), plain_len)
      .is_err()
    {
      return (Err(bad_obfs_err()), buf);
    }
    let (res, returned) = self.inner.send_to(dst, buf).await;
    (res.map(|n| n.saturating_sub(OBFS_HDR_LEN)), returned)
  }

  async fn recv_from(&self, buf: B) -> (LinkResult<(usize, LinkAddr)>, B) {
    let (res, mut buf) = self.inner.recv_from(buf).await;
    match res {
      Ok((wire_len, src)) => match self.open_buf(&mut buf, wire_len, 0) {
        Ok((plain_len, _)) => (Ok((plain_len, src)), buf),
        Err(err) => (Err(err), buf),
      },
      Err(err) => (Err(err), buf),
    }
  }

  async fn recv_meta_from(&self, buf: B) -> (LinkResult<RxMeta>, B) {
    let (res, mut buf) = self.inner.recv_meta_from(buf).await;
    match res {
      Ok(mut meta) => match self.open_buf(&mut buf, meta.len, meta.gso_seg) {
        Ok((plain_len, plain_seg)) => {
          meta.len = plain_len;
          meta.gso_seg = plain_seg;
          (Ok(meta), buf)
        }
        Err(err) => (Err(err), buf),
      },
      Err(err) => (Err(err), buf),
    }
  }

  fn try_send_to(&self, dst: &LinkAddr, buf: &[u8]) -> Option<LinkResult<usize>> {
    let total = OBFS_HDR_LEN + buf.len();
    let mut scratch = self.tx_scratch.borrow_mut();
    if scratch.len() < total {
      scratch.resize(total, 0);
    }
    let ctr = self.next_ctr();
    if self
      .key
      .seal_into(self.dir_client, ctr, buf, &mut scratch[..total])
      .is_err()
    {
      return Some(Err(bad_obfs_err()));
    }
    self
      .inner
      .try_send_to(dst, &scratch[..total])
      .map(|res| res.map(|n| n.saturating_sub(OBFS_HDR_LEN)))
  }

  fn try_recv_from(&self, buf: &mut [u8]) -> Option<LinkResult<(usize, LinkAddr)>> {
    let res = self.inner.try_recv_from(buf)?;
    Some(res.and_then(|(wire_len, src)| {
      if wire_len > buf.len() {
        return Err(bad_obfs_err());
      }
      let plain_len = self
        .key
        .open_shift(&mut buf[..wire_len])
        .map_err(|_| bad_obfs_err())?;
      Ok((plain_len, src))
    }))
  }

  fn try_send_gso_vectored(
    &self,
    dst: &LinkAddr,
    seg_li: &[&[u8]],
    seg_len: u16,
  ) -> Option<LinkResult<usize>> {
    if !self.inner.gso_enabled() || seg_li.is_empty() || seg_li.len() > MAX_GSO_SLICE {
      return None;
    }
    let wire_seg = usize::from(seg_len) + OBFS_HDR_LEN;
    let total_cap: usize = seg_li.iter().map(|s| OBFS_HDR_LEN + s.len()).sum();
    let mut scratch = self.gso_scratch.borrow_mut();
    if scratch.len() < total_cap {
      scratch.resize(total_cap, 0);
    }
    let mut span_li = [(0usize, 0usize); MAX_GSO_SLICE];
    let mut off = 0usize;
    for (idx, seg) in seg_li.iter().enumerate() {
      let ctr = self.next_ctr();
      let len = match self
        .key
        .seal_into(self.dir_client, ctr, seg, &mut scratch[off..])
      {
        Ok(n) => n,
        Err(_) => return Some(Err(bad_obfs_err())),
      };
      span_li[idx] = (off, off + len);
      off += len;
    }
    let mut slice_li: [&[u8]; MAX_GSO_SLICE] = [&[]; MAX_GSO_SLICE];
    for (slot, &(s, e)) in slice_li.iter_mut().zip(&span_li[..seg_li.len()]) {
      *slot = &scratch[s..e];
    }
    let wire_seg_u16 = u16::try_from(wire_seg).ok()?;
    self
      .inner
      .try_send_gso_vectored(dst, &slice_li[..seg_li.len()], wire_seg_u16)
  }

  fn try_send_mmsg(&self, dst: &LinkAddr, pkt_li: &[&[u8]]) -> Option<LinkResult<usize>> {
    if pkt_li.is_empty() || pkt_li.len() > MAX_MMSG_BATCH {
      return None;
    }
    let total_cap: usize = pkt_li.iter().map(|s| OBFS_HDR_LEN + s.len()).sum();
    let mut scratch = self.mmsg_scratch.borrow_mut();
    if scratch.len() < total_cap {
      scratch.resize(total_cap, 0);
    }
    let mut span_li = [(0usize, 0usize); MAX_MMSG_BATCH];
    let mut off = 0usize;
    for (idx, pkt) in pkt_li.iter().enumerate() {
      let ctr = self.next_ctr();
      let len = match self
        .key
        .seal_into(self.dir_client, ctr, pkt, &mut scratch[off..])
      {
        Ok(n) => n,
        Err(_) => return Some(Err(bad_obfs_err())),
      };
      span_li[idx] = (off, off + len);
      off += len;
    }
    let mut slice_li: [&[u8]; MAX_MMSG_BATCH] = [&[]; MAX_MMSG_BATCH];
    for (slot, &(s, e)) in slice_li.iter_mut().zip(&span_li[..pkt_li.len()]) {
      *slot = &scratch[s..e];
    }
    self.inner.try_send_mmsg(dst, &slice_li[..pkt_li.len()])
  }

  fn try_recv_mmsg(
    &self,
    buf_li: &mut [&mut [u8]],
    out_li: &mut [RxMeta],
  ) -> Option<LinkResult<usize>> {
    let cnt = match self.inner.try_recv_mmsg(buf_li, out_li)? {
      Ok(cnt) => cnt,
      Err(err) => return Some(Err(err)),
    };
    let mut kept = 0usize;
    for idx in 0..cnt {
      let wire_len = out_li[idx].len;
      let seg_len = usize::from(out_li[idx].gso_seg);
      if wire_len > buf_li[idx].len() {
        continue;
      }
      let ok = if seg_len > OBFS_HDR_LEN && wire_len > seg_len {
        let mut out_off = 0usize;
        let mut in_off = 0usize;
        let mut all_ok = true;
        while in_off < wire_len {
          let end = (in_off + seg_len).min(wire_len);
          let Ok(plain) = self.key.open_in_place(&mut buf_li[idx][in_off..end]) else {
            all_ok = false;
            break;
          };
          let plain_len = plain.len();
          buf_li[idx].copy_within(
            in_off + OBFS_HDR_LEN..in_off + OBFS_HDR_LEN + plain_len,
            out_off,
          );
          out_off += plain_len;
          in_off = end;
        }
        if all_ok {
          out_li[idx].len = out_off;
          out_li[idx].gso_seg = u16::try_from(seg_len - OBFS_HDR_LEN).unwrap_or(u16::MAX);
        }
        all_ok
      } else if let Ok(plain_len) = self.key.open_shift(&mut buf_li[idx][..wire_len]) {
        out_li[idx].len = plain_len;
        out_li[idx].gso_seg = 0;
        true
      } else {
        false
      };
      if ok {
        if kept != idx {
          buf_li.swap(kept, idx);
          out_li[kept] = out_li[idx];
        }
        kept += 1;
      }
    }
    Some(Ok(kept))
  }

  fn gso_enabled(&self) -> bool {
    self.inner.gso_enabled()
  }
}
