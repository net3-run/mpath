mod async_impl;
mod rx;

use std::{
  cell::{Cell, RefCell},
  io::{Error as IoError, ErrorKind},
  marker::PhantomData,
  ptr,
  rc::Rc,
  time::{SystemTime, UNIX_EPOCH},
};

use aes_gcm::{Aes128Gcm, Aes256Gcm, aead::KeyInit};
use ihash::seed::hash64;
use mpath_link::{AsyncLink, Error as LinkError, LinkMeta, OwnedBuf, Result as LinkResult};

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
        let mixed = (hash64(&fallback, SENDER_SEED_DOMAIN) as u32) & SENDER_ID_MASK;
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
/// AES-256-GCM / AEGIS-128L AEAD (32B header).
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
  fn build(inner: L, key: ObfsKey, mode: ObfsMode, aead: AeadCipher, dir_client: bool) -> Self {
    let hdr_len = mode_hdr_len(mode);
    let mut meta = *inner.meta();
    meta.mtu = meta.mtu.saturating_sub(hdr_len as u16);
    // Every link needs its own 23-bit sender id so sibling paths sharing a
    // session key never reuse the same nonce/keystream prefix.
    let tx_ctr = u64::from(next_sender_id()) << SENDER_SEQ_BITS;
    Self {
      inner,
      key,
      mode,
      aead,
      dir_client,
      tx_ctr: Cell::new(tx_ctr),
      replay: Some(Box::new(RefCell::new(ReplayTable::new()))),
      meta,
      scratch: RefCell::new(Vec::new()),
      _buf: PhantomData,
    }
  }

  /// Wraps `inner` with per-session `ihash` obfuscation `key` and direction flag `dir_client`.
  #[must_use]
  pub fn new(inner: L, key: ObfsKey, dir_client: bool) -> Self {
    Self::build(inner, key, ObfsMode::Ihash, AeadCipher::None, dir_client)
  }

  /// Wraps `inner` with single-pass AES-128-GCM AEAD using `key` and direction flag `dir_client`.
  #[must_use]
  pub fn new_aead(inner: L, key: ObfsKey, dir_client: bool) -> Self {
    let aead = AeadCipher::Aes128(Box::new(key.aead_cipher()));
    Self::build(inner, key, ObfsMode::Aes128Gcm, aead, dir_client)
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
    Self::build(inner, key, ObfsMode::Aes256Gcm, aead, dir_client)
  }

  /// Wraps `inner` with single-pass AEGIS-128L (AES rounds only, no GHASH).
  #[must_use]
  pub fn new_aegis(inner: L, key: ObfsKey, dir_client: bool) -> Self {
    Self::build(
      inner,
      key,
      ObfsMode::Aegis128L,
      AeadCipher::Aegis128L,
      dir_client,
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
    Self::build(
      inner,
      key,
      ObfsMode::Aes256Gcm,
      AeadCipher::Aes256 { tx, rx },
      dir_client,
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
  pub(super) fn is_nonce_exhausted(&self) -> bool {
    (self.tx_ctr.get() & SENDER_SEQ_MASK) == SENDER_SEQ_MASK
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
  fn seal_batch_into<'a, const N: usize>(
    &self,
    pkt_li: &[&[u8]],
    scratch: &'a mut Vec<u8>,
    slice_out: &mut [&'a [u8]; N],
  ) -> LinkResult<()> {
    if pkt_li.len() > N {
      return Err(LinkError::Config);
    }
    let hdr_len = self.hdr_len();
    let mut total_cap = 0usize;
    for pkt in pkt_li {
      let frame_len = hdr_len
        .checked_add(pkt.len())
        .ok_or(LinkError::MsgTooLarge {
          max: usize::MAX,
          got: usize::MAX,
        })?;
      total_cap = total_cap
        .checked_add(frame_len)
        .ok_or(LinkError::MsgTooLarge {
          max: usize::MAX,
          got: usize::MAX,
        })?;
    }
    if scratch.len() < total_cap {
      scratch.resize(total_cap, 0);
    }
    let mut span_li = [(0usize, 0usize); N];
    let mut off = 0usize;
    for (pkt, span) in pkt_li.iter().zip(span_li.iter_mut()) {
      let end = off + hdr_len + pkt.len();
      scratch[off + hdr_len..end].copy_from_slice(pkt);
      let len = self.seal_in_place_buf(&mut scratch[off..end], pkt.len())?;
      *span = (off, off + len);
      off += len;
    }
    for (slot, &(s, e)) in slice_out.iter_mut().zip(&span_li[..pkt_li.len()]) {
      *slot = &scratch[s..e];
    }
    Ok(())
  }
}
