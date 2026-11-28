use std::{
  cell::{Cell, RefCell},
  io::{Error as IoError, ErrorKind},
  marker::PhantomData,
  ptr,
  rc::Rc,
  time::{SystemTime, UNIX_EPOCH},
};

use aes_gcm::{Aes128Gcm, Aes256Gcm, aead::KeyInit};
use bytes::{Buf, BytesMut};
use ihash::seed::hash64;
use mpath_link::{
  AsyncLink, Error as LinkError, LinkAddr, LinkMeta, OwnedBuf, Result as LinkResult, RxMeta,
};

use crate::key::{
  OBFS_AEAD_HDR_LEN, OBFS_HDR_LEN, ObfsKey, ObfsMode, ReplayTable, SENDER_SEQ_BITS, SENDER_SEQ_MASK,
};

const MAX_GSO_SLICE: usize = 64;
const MAX_MMSG_BATCH: usize = 64;
const MMSG_BAD_RETRY_MAX: usize = 8;
const SENDER_ID_MASK: u32 = (1 << 23) - 1;
const SENDER_SEED_DOMAIN: u64 = 0x6D70_6174_685F_7369;

thread_local! {
  static SENDER_ID_SEQ: Cell<u32> = const { Cell::new(0) };
}

fn next_sender_id() -> u32 {
  SENDER_ID_SEQ.with(|c| {
    let mut cur = c.get();
    if cur == 0 {
      // Seed every participating core from a CSPRNG so two paths created at the
      // same instant on different cores never share a nonce prefix.
      let mut seed = [0u8; 4];
      cur = if getrandom::fill(&mut seed).is_ok() {
        (u32::from_le_bytes(seed) & SENDER_ID_MASK).max(1)
      } else {
        let mut fallback = [0u8; 16];
        let nanos = SystemTime::now()
          .duration_since(UNIX_EPOCH)
          .map_or(0u64, |d| d.as_nanos() as u64);
        fallback[..8].copy_from_slice(&nanos.to_le_bytes());
        fallback[8..].copy_from_slice(&(ptr::from_ref(c) as usize as u64).to_le_bytes());
        let mixed =
          u32::try_from(hash64(&fallback, SENDER_SEED_DOMAIN)).unwrap_or(1) & SENDER_ID_MASK;
        mixed.max(1)
      };
    }
    let next = (cur + 1) & SENDER_ID_MASK;
    c.set(next.max(1));
    cur
  })
}

const fn mode_hdr_len(mode: ObfsMode) -> usize {
  match mode {
    ObfsMode::Ihash => OBFS_HDR_LEN,
    ObfsMode::Aes128Gcm | ObfsMode::Aes256Gcm | ObfsMode::Aegis128L => OBFS_AEAD_HDR_LEN,
  }
}

fn bad_obfs_err() -> LinkError {
  LinkError::Io(IoError::new(
    ErrorKind::InvalidData,
    "obfuscation verification failed",
  ))
}

enum AeadCipher {
  None,
  Aes128(Box<Aes128Gcm>),
  Aegis128L,
  Aes256 {
    tx: Rc<Aes256Gcm>,
    rx: Rc<Aes256Gcm>,
  },
}

/// Zero-copy packet protection wrapper over any [`AsyncLink<B>`], supporting
/// `ihash` obfuscation (20B header) and single-pass AES-128-GCM / directional
/// AES-256-GCM AEAD (32B header).
pub struct ObfsLink<L, B> {
  inner: L,
  key: ObfsKey,
  mode: ObfsMode,
  aead: AeadCipher,
  dir_client: bool,
  tx_ctr: Cell<u64>,
  replay: Option<Box<RefCell<ReplayTable>>>,
  meta: LinkMeta,
  scratch: RefCell<Vec<u8>>,
  _buf: PhantomData<fn() -> B>,
}

impl<L, B> ObfsLink<L, B>
where
  L: AsyncLink<B>,
  B: OwnedBuf,
{
  fn build(
    inner: L,
    key: ObfsKey,
    mode: ObfsMode,
    aead: AeadCipher,
    dir_client: bool,
    tx_ctr: u64,
    replay: Option<ReplayTable>,
  ) -> Self {
    let hdr_len = mode_hdr_len(mode);
    let mut meta = *inner.meta();
    meta.mtu = meta.mtu.saturating_sub(hdr_len as u16);
    Self {
      inner,
      key,
      mode,
      aead,
      dir_client,
      tx_ctr: Cell::new(tx_ctr),
      replay: replay.map(|table| Box::new(RefCell::new(table))),
      meta,
      scratch: RefCell::new(Vec::new()),
      _buf: PhantomData,
    }
  }

  /// Wraps `inner` with per-session `ihash` obfuscation `key` and direction flag `dir_client`.
  #[must_use]
  pub fn new(inner: L, key: ObfsKey, dir_client: bool) -> Self {
    // Every link needs its own 23-bit sender id even in `ihash` mode: sibling
    // paths share the session key, and a per-link sequence starting at 0 would
    // reuse the same keystream (nonce) across paths.
    let tx_ctr = u64::from(next_sender_id()) << SENDER_SEQ_BITS;
    Self::build(
      inner,
      key,
      ObfsMode::Ihash,
      AeadCipher::None,
      dir_client,
      tx_ctr,
      Some(ReplayTable::new()),
    )
  }

  /// Wraps `inner` with single-pass AES-128-GCM AEAD using `key` and direction flag `dir_client`.
  #[must_use]
  pub fn new_aead(inner: L, key: ObfsKey, dir_client: bool) -> Self {
    let aead = AeadCipher::Aes128(Box::new(key.aead_cipher()));
    let tx_ctr = u64::from(next_sender_id()) << SENDER_SEQ_BITS;
    Self::build(
      inner,
      key,
      ObfsMode::Aes128Gcm,
      aead,
      dir_client,
      tx_ctr,
      Some(ReplayTable::new()),
    )
  }

  /// Wraps `inner` with directional AES-256-GCM AEAD using separate TX/RX keys,
  /// globally disjoint per-socket 23-bit `sender_id` nonces, and an enabled
  /// [`ReplayTable`] anti-replay guard.
  #[must_use]
  pub fn new_aead256(
    inner: L,
    key: ObfsKey,
    tx_key: [u8; 32],
    rx_key: [u8; 32],
    dir_client: bool,
  ) -> Self {
    let aead = AeadCipher::Aes256 {
      tx: Rc::new(Aes256Gcm::new((&tx_key).into())),
      rx: Rc::new(Aes256Gcm::new((&rx_key).into())),
    };
    let tx_ctr = u64::from(next_sender_id()) << SENDER_SEQ_BITS;
    Self::build(
      inner,
      key,
      ObfsMode::Aes256Gcm,
      aead,
      dir_client,
      tx_ctr,
      Some(ReplayTable::new()),
    )
  }

  /// Wraps `inner` with single-pass AEGIS-128L (AES rounds only, no GHASH).
  #[must_use]
  pub fn new_aegis(inner: L, key: ObfsKey, dir_client: bool) -> Self {
    let tx_ctr = u64::from(next_sender_id()) << SENDER_SEQ_BITS;
    Self::build(
      inner,
      key,
      ObfsMode::Aegis128L,
      AeadCipher::Aegis128L,
      dir_client,
      tx_ctr,
      Some(ReplayTable::new()),
    )
  }

  /// Wraps `inner` while sharing already-expanded directional AES-256-GCM
  /// ciphers, so a punch pool of many sockets pays key expansion twice instead
  /// of once per socket and direction.
  #[must_use]
  pub fn new_aead256_shared(
    inner: L,
    key: ObfsKey,
    tx: Rc<Aes256Gcm>,
    rx: Rc<Aes256Gcm>,
    dir_client: bool,
  ) -> Self {
    let tx_ctr = u64::from(next_sender_id()) << SENDER_SEQ_BITS;
    Self::build(
      inner,
      key,
      ObfsMode::Aes256Gcm,
      AeadCipher::Aes256 { tx, rx },
      dir_client,
      tx_ctr,
      Some(ReplayTable::new()),
    )
  }

  /// Enables strict sliding-window anti-replay and direction validation.
  #[must_use]
  pub fn with_replay_guard(mut self) -> Self {
    if self.replay.is_none() {
      self.replay = Some(Box::new(RefCell::new(ReplayTable::new())));
    }
    self
  }

  /// Disables anti-replay and direction validation for a carrier that already
  /// enforces both at a higher layer. Do not use on untrusted networks.
  #[must_use]
  pub fn without_replay_guard(mut self) -> Self {
    self.replay = None;
    self
  }

  /// Overrides the starting transmit sequence number while keeping this link's
  /// unique sender id, so probe traffic cannot alias another socket's nonce.
  #[must_use]
  pub fn with_tx_ctr(self, seq: u64) -> Self {
    let sender_bits = self.tx_ctr.get() & !SENDER_SEQ_MASK;
    self.tx_ctr.set(sender_bits | (seq & SENDER_SEQ_MASK));
    self
  }

  /// Transforms the wrapped link type while preserving key, mode, replay guard, and counter.
  #[must_use]
  pub fn map_inner<L2: AsyncLink<B>>(self, f: impl FnOnce(L) -> L2) -> ObfsLink<L2, B> {
    let inner = f(self.inner);
    let hdr_len = mode_hdr_len(self.mode);
    let mut meta = *inner.meta();
    meta.mtu = meta.mtu.saturating_sub(hdr_len as u16);
    ObfsLink {
      inner,
      key: self.key,
      mode: self.mode,
      aead: self.aead,
      dir_client: self.dir_client,
      tx_ctr: self.tx_ctr,
      replay: self.replay,
      meta,
      scratch: self.scratch,
      _buf: PhantomData,
    }
  }

  /// Header byte overhead for this wrapper (`20` for `Ihash`, `32` for AEAD modes).
  #[must_use]
  #[inline]
  pub const fn hdr_len(&self) -> usize {
    mode_hdr_len(self.mode)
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

  /// Protection mode active on this link.
  #[must_use]
  pub const fn mode(&self) -> ObfsMode {
    self.mode
  }

  /// Unwraps the inner link.
  #[must_use]
  pub fn into_inner(self) -> L {
    self.inner
  }

  #[inline]
  fn next_ctr(&self) -> LinkResult<u64> {
    let ctr = self.tx_ctr.get();
    let sender_bits = ctr & !SENDER_SEQ_MASK;
    let seq = ctr & SENDER_SEQ_MASK;
    if seq == SENDER_SEQ_MASK {
      return Err(LinkError::NonceExhausted);
    }
    let next_seq = seq + 1;
    self.tx_ctr.set(sender_bits | next_seq);
    Ok(ctr)
  }

  #[inline]
  fn seal_in_place_buf(&self, buf: &mut [u8], plain_len: usize) -> LinkResult<usize> {
    let ctr = self.next_ctr()?;
    match (self.mode, &self.aead) {
      (ObfsMode::Ihash, _) => self
        .key
        .seal_in_place(self.dir_client, ctr, buf, plain_len)
        .map_err(|_| bad_obfs_err()),
      (ObfsMode::Aes128Gcm, AeadCipher::Aes128(cipher)) => self
        .key
        .seal_aead_in_place(cipher, self.dir_client, ctr, buf, plain_len)
        .map_err(|_| bad_obfs_err()),
      (ObfsMode::Aes256Gcm, AeadCipher::Aes256 { tx, .. }) => self
        .key
        .seal_aead256_in_place(tx, self.dir_client, ctr, buf, plain_len)
        .map_err(|_| bad_obfs_err()),
      (ObfsMode::Aegis128L, AeadCipher::Aegis128L) => self
        .key
        .seal_aegis_in_place(self.dir_client, ctr, buf, plain_len)
        .map_err(|_| bad_obfs_err()),
      _ => Err(bad_obfs_err()),
    }
  }

  #[inline]
  fn open_one<'a>(&self, pkt: &'a mut [u8]) -> Option<&'a mut [u8]> {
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
      (ObfsMode::Aegis128L, AeadCipher::Aegis128L) => self.key.open_aegis_in_place(pkt, guard).ok(),
      _ => None,
    }
  }

  /// Opens a single datagram or a `UDP_GRO` coalesced batch in `slice`, isolating
  /// any corrupted/replayed segment without discarding sibling segments.
  #[inline]
  fn open_pkt_in_place(&self, slice: &mut [u8], gso_seg: u16) -> Option<(usize, u16)> {
    let hdr_len = self.hdr_len();
    let wire_len = slice.len();
    let seg_len = usize::from(gso_seg);
    if seg_len > 0 && wire_len > seg_len {
      if seg_len <= hdr_len {
        return None;
      }
      let plain_seg = seg_len - hdr_len;
      let mut out_off = 0usize;
      let mut in_off = 0usize;
      let mut good_cnt = 0usize;
      while in_off < wire_len {
        let end = (in_off + seg_len).min(wire_len);
        let Ok(plain_len) = self
          .open_one(&mut slice[in_off..end])
          .map(|p| p.len())
          .ok_or(())
        else {
          in_off = end;
          continue;
        };
        slice.copy_within(in_off + hdr_len..in_off + hdr_len + plain_len, out_off);
        out_off += plain_len;
        good_cnt += 1;
        in_off = end;
      }
      if good_cnt == 0 {
        return None;
      }
      let out_seg = if good_cnt > 1 && out_off > plain_seg {
        u16::try_from(plain_seg).unwrap_or(u16::MAX)
      } else {
        0
      };
      Some((out_off, out_seg))
    } else {
      let plain_len = self.open_one(slice)?.len();
      Some((plain_len, 0))
    }
  }

  #[inline]
  fn seal_batch_into<'a, const N: usize>(
    &self,
    pkt_li: &[&[u8]],
    scratch: &'a mut Vec<u8>,
    slice_out: &mut [&'a [u8]; N],
  ) -> LinkResult<()> {
    let hdr_len = self.hdr_len();
    let total_cap: usize = pkt_li.iter().map(|s| hdr_len + s.len()).sum();
    if scratch.len() < total_cap {
      scratch.resize(total_cap, 0);
    }
    let mut span_li = [(0usize, 0usize); N];
    let mut off = 0usize;
    for (idx, pkt) in pkt_li.iter().enumerate() {
      let end = off + hdr_len + pkt.len();
      scratch[off + hdr_len..end].copy_from_slice(pkt);
      let len = self.seal_in_place_buf(&mut scratch[off..end], pkt.len())?;
      span_li[idx] = (off, off + len);
      off += len;
    }
    for (slot, &(s, e)) in slice_out.iter_mut().zip(&span_li[..pkt_li.len()]) {
      *slot = &scratch[s..e];
    }
    Ok(())
  }

  /// Opens one wire datagram and returns `(plain_len, out_seg, header_shift)`.
  #[inline]
  fn open_plain(
    &self,
    buf: &mut [u8],
    wire_len: usize,
    gso_seg: u16,
  ) -> LinkResult<(usize, u16, usize)> {
    if wire_len > buf.len() {
      return Err(bad_obfs_err());
    }
    let seg_len = usize::from(gso_seg);
    if seg_len > 0 && wire_len > seg_len {
      let (plain_len, out_seg) = self
        .open_pkt_in_place(&mut buf[..wire_len], gso_seg)
        .ok_or_else(bad_obfs_err)?;
      return Ok((plain_len, out_seg, 0));
    }
    let plain_len = self
      .open_one(&mut buf[..wire_len])
      .ok_or_else(bad_obfs_err)?
      .len();
    Ok((plain_len, 0, self.hdr_len()))
  }

  /// Zero-copy RX unwrap: single packets advance `buf` cursor by `hdr_len` (no `memmove`);
  /// GRO batches strip per-segment headers while isolating single bad segments.
  #[inline]
  fn open_buf(&self, buf: &mut B, wire_len: usize, gso_seg: u16) -> LinkResult<(usize, u16)> {
    let (plain_len, out_seg, shift) = self.open_plain(buf.as_mut_slice(), wire_len, gso_seg)?;
    if shift > 0 {
      buf.advance(shift);
    }
    buf.truncate(plain_len);
    Ok((plain_len, out_seg))
  }

  fn open_bytes(
    &self,
    buf: &mut BytesMut,
    wire_len: usize,
    gso_seg: u16,
  ) -> LinkResult<(usize, u16)> {
    let (plain_len, out_seg, shift) = self.open_plain(buf.as_mut(), wire_len, gso_seg)?;
    if shift > 0 {
      buf.advance(shift);
    }
    buf.truncate(plain_len);
    Ok((plain_len, out_seg))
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

  #[inline]
  fn tx_headroom(&self) -> usize {
    self.inner.tx_headroom() + self.hdr_len()
  }

  #[inline]
  fn seal_tx_buf(&self, buf: &mut B) -> LinkResult<()> {
    let plain_len = buf.len();
    let hdr_len = self.hdr_len();
    if !buf.unadvance(hdr_len) {
      let total = hdr_len + plain_len;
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
    Ok(())
  }

  async fn send_prepared_to(&self, dst: &LinkAddr, buf: B) -> (LinkResult<usize>, B) {
    let hdr_len = self.hdr_len();
    let (res, returned) = self.inner.send_to(dst, buf).await;
    (res.map(|n| n.saturating_sub(hdr_len)), returned)
  }

  #[inline]
  fn try_send_prepared_to(&self, dst: &LinkAddr, buf: &[u8]) -> Option<LinkResult<usize>> {
    let hdr_len = self.hdr_len();
    self
      .inner
      .try_send_to(dst, buf)
      .map(|res| res.map(|n| n.saturating_sub(hdr_len)))
  }

  #[inline]
  fn try_send_prepared_gso(
    &self,
    dst: &LinkAddr,
    seg_li: &[&[u8]],
    seg_len: u16,
  ) -> Option<LinkResult<usize>> {
    self.inner.try_send_gso_vectored(dst, seg_li, seg_len)
  }

  #[inline]
  fn try_send_prepared_mmsg(&self, dst: &LinkAddr, pkt_li: &[&[u8]]) -> Option<LinkResult<usize>> {
    self.inner.try_send_mmsg(dst, pkt_li)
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

  async fn recv_meta_bytes(&self, buf: BytesMut) -> (LinkResult<RxMeta>, BytesMut) {
    let (res, mut buf) = self.inner.recv_meta_bytes(buf).await;
    match res {
      Ok(mut meta) => match self.open_bytes(&mut buf, meta.len, meta.gso_seg) {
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
    let hdr_len = self.hdr_len();
    let total = hdr_len + buf.len();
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
    let hdr_len = self.hdr_len();
    for _ in 0..MMSG_BAD_RETRY_MAX {
      let cnt = match self.inner.try_recv_mmsg(buf_li, out_li)? {
        Ok(0) => return Some(Ok(0)),
        Ok(cnt) => cnt,
        Err(err) => return Some(Err(err)),
      };
      let mut kept = 0usize;
      for idx in 0..cnt {
        let wire_len = out_li[idx].len;
        let gso_seg = out_li[idx].gso_seg;
        if wire_len > buf_li[idx].len() {
          continue;
        }
        let seg_len = usize::from(gso_seg);
        let opened = if seg_len > 0 && wire_len > seg_len {
          self.open_pkt_in_place(&mut buf_li[idx][..wire_len], gso_seg)
        } else if let Some(plain_len) = self.open_one(&mut buf_li[idx][..wire_len]).map(|p| p.len())
        {
          buf_li[idx].copy_within(hdr_len..hdr_len + plain_len, 0);
          Some((plain_len, 0))
        } else {
          None
        };
        if let Some((plain_len, out_seg)) = opened {
          if kept != idx {
            let (head, tail) = buf_li.split_at_mut(idx);
            if head[kept].len() < plain_len {
              continue;
            }
            head[kept][..plain_len].copy_from_slice(&tail[0][..plain_len]);
            out_li[kept] = out_li[idx];
          }
          out_li[kept].len = plain_len;
          out_li[kept].gso_seg = out_seg;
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
