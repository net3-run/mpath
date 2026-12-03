use aes_gcm::{
  Aes128Gcm, Aes256Gcm,
  aead::{
    AeadCore, AeadInOut, KeyInit,
    consts::{U12, U16},
  },
};
use chacha20::{
  ChaCha20,
  cipher::{KeyIvInit, StreamCipher, StreamCipherSeek},
};
use poly1305::{Poly1305, universal_hash::KeyInit as PolyKeyInit};
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, Zeroizing};

use crate::{Error, Result};

const CHACHA_KEY_LEN: usize = 32;

/// Initialized AEAD cipher paired with its 12-byte GCM nonce.
type CipherInit<C> = (Box<C>, [u8; 12]);

/// Keystream-backed PRNG seeded once per cipher state to avoid per-packet `getrandom` syscalls.
struct PadRng {
  key: [u8; 32],
  ctr: u64,
  buf: [u8; 64],
  off: usize,
}

impl Drop for PadRng {
  fn drop(&mut self) {
    self.key.zeroize();
    self.buf.zeroize();
  }
}

impl PadRng {
  fn new() -> Result<Self> {
    let mut key = [0u8; 32];
    getrandom::fill(&mut key).map_err(|_| Error::Crypto("getrandom pad"))?;
    Ok(Self {
      key,
      ctr: 0,
      buf: [0u8; 64],
      off: 64,
    })
  }

  fn fill_bytes(&mut self, mut dst: &mut [u8]) {
    while !dst.is_empty() {
      if self.off == 64 {
        self.buf.fill(0);
        let mut nonce = [0u8; 12];
        nonce[4..12].copy_from_slice(&self.ctr.to_be_bytes());
        self.ctr = self.ctr.wrapping_add(1);
        ChaCha20::new((&self.key).into(), (&nonce).into()).apply_keystream(&mut self.buf);
        self.off = 0;
      }
      let avail = 64 - self.off;
      let take = avail.min(dst.len());
      dst[..take].copy_from_slice(&self.buf[self.off..self.off + take]);
      self.off += take;
      dst = &mut dst[take..];
    }
  }
}

/// Symmetric cipher negotiated for an SSHv2 transport direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CipherKind {
  None,
  ChaCha20Poly1305,
  Aes256Gcm,
  Aes128Gcm,
}

impl CipherKind {
  /// Returns the SSH algorithm name on the wire.
  #[must_use]
  pub const fn name(self) -> &'static str {
    match self {
      Self::None => "none",
      Self::ChaCha20Poly1305 => "chacha20-poly1305@openssh.com",
      Self::Aes256Gcm => "aes256-gcm@openssh.com",
      Self::Aes128Gcm => "aes128-gcm@openssh.com",
    }
  }

  /// Parses an SSH cipher identifier from KEX negotiation.
  #[must_use]
  pub fn from_name(name: &str) -> Option<Self> {
    match name {
      "none" => Some(Self::None),
      "chacha20-poly1305@openssh.com" => Some(Self::ChaCha20Poly1305),
      "aes256-gcm@openssh.com" => Some(Self::Aes256Gcm),
      "aes128-gcm@openssh.com" => Some(Self::Aes128Gcm),
      _ => None,
    }
  }

  /// Required symmetric encryption key length in bytes.
  #[must_use]
  pub const fn key_len(self) -> usize {
    match self {
      Self::None => 0,
      Self::ChaCha20Poly1305 => 64,
      Self::Aes256Gcm => 32,
      Self::Aes128Gcm => 16,
    }
  }

  /// Required initial IV length in bytes.
  #[must_use]
  pub const fn iv_len(self) -> usize {
    match self {
      Self::None | Self::ChaCha20Poly1305 => 0,
      Self::Aes256Gcm | Self::Aes128Gcm => 12,
    }
  }

  /// Authentication tag length appended after ciphertext.
  #[must_use]
  pub const fn tag_len(self) -> usize {
    match self {
      Self::None => 0,
      Self::ChaCha20Poly1305 | Self::Aes256Gcm | Self::Aes128Gcm => 16,
    }
  }

  /// Cipher block alignment for padding calculation (RFC 4253 / RFC 5647).
  #[must_use]
  pub const fn block_size(self) -> usize {
    match self {
      Self::None | Self::ChaCha20Poly1305 => 8,
      Self::Aes256Gcm | Self::Aes128Gcm => 16,
    }
  }
}

/// Active per-direction AEAD cipher state maintaining sequence, GCM IV, and padding PRNG state.
pub(crate) struct CipherState {
  inner: CipherInner,
  pad_rng: Option<PadRng>,
}

enum CipherInner {
  None,
  ChaCha20Poly1305 {
    k2: [u8; CHACHA_KEY_LEN],
    k1: [u8; CHACHA_KEY_LEN],
  },
  Aes256Gcm {
    cipher: Box<Aes256Gcm>,
    iv: [u8; 12],
  },
  Aes128Gcm {
    cipher: Box<Aes128Gcm>,
    iv: [u8; 12],
  },
}

impl Drop for CipherInner {
  fn drop(&mut self) {
    match self {
      Self::None => {}
      Self::ChaCha20Poly1305 { k2, k1 } => {
        k2.zeroize();
        k1.zeroize();
      }
      Self::Aes256Gcm { iv, .. } | Self::Aes128Gcm { iv, .. } => {
        iv.zeroize();
      }
    }
  }
}

impl CipherState {
  #[must_use]
  pub(crate) const fn none() -> Self {
    Self {
      inner: CipherInner::None,
      pad_rng: None,
    }
  }

  pub(crate) fn from_kex(kind: CipherKind, iv: &[u8], key: &[u8]) -> Result<Self> {
    match kind {
      CipherKind::None => Ok(Self::none()),
      CipherKind::ChaCha20Poly1305 => {
        if key.len() < 64 {
          return Err(Error::Crypto("chacha20 key too short"));
        }
        let mut k2 = [0u8; CHACHA_KEY_LEN];
        let mut k1 = [0u8; CHACHA_KEY_LEN];
        k2.copy_from_slice(&key[..32]);
        k1.copy_from_slice(&key[32..64]);
        Ok(Self {
          inner: CipherInner::ChaCha20Poly1305 { k2, k1 },
          pad_rng: Some(PadRng::new()?),
        })
      }
      CipherKind::Aes256Gcm => {
        let (cipher, iv) = init_gcm(key, iv, 32, "aes256-gcm key/iv too short", "aes256 key")?;
        Ok(Self {
          inner: CipherInner::Aes256Gcm { cipher, iv },
          pad_rng: Some(PadRng::new()?),
        })
      }
      CipherKind::Aes128Gcm => {
        let (cipher, iv) = init_gcm(key, iv, 16, "aes128-gcm key/iv too short", "aes128 key")?;
        Ok(Self {
          inner: CipherInner::Aes128Gcm { cipher, iv },
          pad_rng: Some(PadRng::new()?),
        })
      }
    }
  }

  #[must_use]
  pub(crate) const fn kind(&self) -> CipherKind {
    match &self.inner {
      CipherInner::None => CipherKind::None,
      CipherInner::ChaCha20Poly1305 { .. } => CipherKind::ChaCha20Poly1305,
      CipherInner::Aes256Gcm { .. } => CipherKind::Aes256Gcm,
      CipherInner::Aes128Gcm { .. } => CipherKind::Aes128Gcm,
    }
  }

  /// Encrypts one padded SSH payload (`pad_len || payload || padding`) into a full wire packet.
  pub(crate) fn seal_packet(&mut self, seq: u32, payload: &[u8]) -> Result<Vec<u8>> {
    let kind = self.kind();
    let align = kind.block_size();
    let base_len = 1usize
      .checked_add(payload.len())
      .ok_or_else(|| Error::Protocol("packet too large".into()))?;
    // Minimum padding length is 4, and (for AEAD encrypting only body, not 4-byte length)
    // padded body length must align cleanly. For `None`, `4 + base_len + pad` aligns to 8.
    let unpadded = if kind.tag_len() == 0 {
      4usize
        .checked_add(base_len)
        .ok_or_else(|| Error::Protocol("packet too large".into()))?
    } else {
      base_len
    };
    let mut pad_len = align - (unpadded % align);
    if pad_len < 4 {
      pad_len += align;
    }
    let body_len = base_len
      .checked_add(pad_len)
      .ok_or_else(|| Error::Protocol("packet too large".into()))?;
    let body_u32 =
      u32::try_from(body_len).map_err(|_| Error::Protocol("packet too large".into()))?;

    // Padding is at most `block_size + 3` (19) bytes, so a stack buffer avoids an allocation.
    let mut pad_buf = [0u8; 32];
    let pad = pad_buf
      .get_mut(..pad_len)
      .ok_or_else(|| Error::Protocol("padding overflow".into()))?;
    if let Some(rng) = self.pad_rng.as_mut() {
      rng.fill_bytes(pad);
    }

    let wire_cap = 4usize
      .checked_add(body_len)
      .and_then(|n| n.checked_add(kind.tag_len()))
      .ok_or_else(|| Error::Protocol("packet too large".into()))?;
    let mut packet = Vec::with_capacity(wire_cap);
    packet.extend_from_slice(&body_u32.to_be_bytes());
    packet.push(u8::try_from(pad_len).map_err(|_| Error::Protocol("padding overflow".into()))?);
    packet.extend_from_slice(payload);
    packet.extend_from_slice(pad);

    match &mut self.inner {
      CipherInner::None => Ok(packet),
      CipherInner::ChaCha20Poly1305 { k2, k1 } => {
        let nonce = chacha_nonce(seq);
        let (len_bytes, body_bytes) = packet.split_at_mut(4);
        ChaCha20::new((&*k1).into(), (&nonce).into()).apply_keystream(len_bytes);
        let mut main = ChaCha20::new((&*k2).into(), (&nonce).into());
        let mut poly_raw = Zeroizing::new([0u8; 32]);
        main.apply_keystream(poly_raw.as_mut());
        main.seek(64);
        main.apply_keystream(body_bytes);
        let mac = <Poly1305 as PolyKeyInit>::new((&*poly_raw).into());
        let tag = mac.compute_unpadded(&packet);
        packet.extend_from_slice(tag.as_slice());
        Ok(packet)
      }
      CipherInner::Aes256Gcm { cipher, iv } => {
        seal_gcm(cipher.as_ref(), iv, &mut packet, "aes256-gcm encrypt")?;
        Ok(packet)
      }
      CipherInner::Aes128Gcm { cipher, iv } => {
        seal_gcm(cipher.as_ref(), iv, &mut packet, "aes128-gcm encrypt")?;
        Ok(packet)
      }
    }
  }

  /// Decrypts the 4-byte wire length prefix without mutating key/IV state.
  pub(crate) fn peek_packet_len(&self, seq: u32, enc_len: [u8; 4]) -> Result<usize> {
    let raw = match &self.inner {
      CipherInner::None | CipherInner::Aes256Gcm { .. } | CipherInner::Aes128Gcm { .. } => enc_len,
      CipherInner::ChaCha20Poly1305 { k1, .. } => {
        let mut len_buf = enc_len;
        let nonce = chacha_nonce(seq);
        ChaCha20::new(k1.into(), (&nonce).into()).apply_keystream(&mut len_buf);
        len_buf
      }
    };
    let len = u32::from_be_bytes(raw) as usize;
    if !(5..=512 * 1024).contains(&len) {
      return Err(Error::Protocol(format!("invalid ssh packet length: {len}")));
    }
    Ok(len)
  }

  /// Verifies authentication tag and decrypts `enc_len || body || tag`, returning unpadded payload.
  pub(crate) fn open_packet(&mut self, seq: u32, frame: &mut [u8]) -> Result<Vec<u8>> {
    let kind = self.kind();
    let tag_len = kind.tag_len();
    if frame.len() < 4 + tag_len {
      return Err(Error::Protocol("truncated ssh frame".into()));
    }
    let body_end = frame.len() - tag_len;
    match &mut self.inner {
      CipherInner::None => {}
      CipherInner::ChaCha20Poly1305 { k2, .. } => {
        let nonce = chacha_nonce(seq);
        let mut main = ChaCha20::new((&*k2).into(), (&nonce).into());
        let mut poly_raw = Zeroizing::new([0u8; 32]);
        main.apply_keystream(poly_raw.as_mut());
        let expected_tag =
          <Poly1305 as PolyKeyInit>::new((&*poly_raw).into()).compute_unpadded(&frame[..body_end]);
        let actual_tag = &frame[body_end..];
        if expected_tag.as_slice().ct_eq(actual_tag).unwrap_u8() != 1 {
          return Err(Error::Crypto("chacha20-poly1305 tag mismatch"));
        }
        main.seek(64);
        main.apply_keystream(&mut frame[4..body_end]);
      }
      CipherInner::Aes256Gcm { cipher, iv } => {
        let (msg_part, tag_part) = frame.split_at_mut(body_end);
        open_gcm(
          cipher.as_ref(),
          iv,
          msg_part,
          tag_part,
          "aes256-gcm tag len",
          "aes256-gcm tag mismatch",
        )?;
      }
      CipherInner::Aes128Gcm { cipher, iv } => {
        let (msg_part, tag_part) = frame.split_at_mut(body_end);
        open_gcm(
          cipher.as_ref(),
          iv,
          msg_part,
          tag_part,
          "aes128-gcm tag len",
          "aes128-gcm tag mismatch",
        )?;
      }
    }

    let body = &frame[4..body_end];
    if body.is_empty() {
      return Err(Error::Protocol("empty ssh packet body".into()));
    }
    let aligned_len = if tag_len == 0 {
      4 + body.len()
    } else {
      body.len()
    };
    if aligned_len % kind.block_size() != 0 {
      return Err(Error::Protocol("unaligned ssh packet length".into()));
    }
    let pad_len = usize::from(body[0]);
    if pad_len < 4 || pad_len + 1 > body.len() {
      return Err(Error::Protocol("invalid ssh padding length".into()));
    }
    Ok(body[1..body.len() - pad_len].to_vec())
  }
}

#[inline]
fn init_gcm<C: KeyInit>(
  key: &[u8],
  iv: &[u8],
  key_len: usize,
  short_err: &'static str,
  init_err: &'static str,
) -> Result<CipherInit<C>> {
  if key.len() < key_len || iv.len() < 12 {
    return Err(Error::Crypto(short_err));
  }
  let cipher = C::new_from_slice(&key[..key_len]).map_err(|_| Error::Crypto(init_err))?;
  let mut v = [0u8; 12];
  v.copy_from_slice(&iv[..12]);
  Ok((Box::new(cipher), v))
}

#[inline]
fn seal_gcm<C>(
  cipher: &C,
  iv: &mut [u8; 12],
  packet: &mut Vec<u8>,
  err_msg: &'static str,
) -> Result<()>
where
  C: AeadInOut + AeadCore<NonceSize = U12, TagSize = U16>,
{
  let nonce = *iv;
  bump_gcm_iv(iv);
  let (aad, body) = packet.split_at_mut(4);
  let tag = cipher
    .encrypt_inout_detached((&nonce).into(), aad, body.into())
    .map_err(|_| Error::Crypto(err_msg))?;
  packet.extend_from_slice(tag.as_slice());
  Ok(())
}

#[inline]
fn open_gcm<C>(
  cipher: &C,
  iv: &mut [u8; 12],
  msg_part: &mut [u8],
  tag_part: &[u8],
  len_err: &'static str,
  tag_err: &'static str,
) -> Result<()>
where
  C: AeadInOut + AeadCore<NonceSize = U12, TagSize = U16>,
{
  let nonce = *iv;
  let (aad, body) = msg_part.split_at_mut(4);
  let tag_arr: [u8; 16] = tag_part.try_into().map_err(|_| Error::Crypto(len_err))?;
  cipher
    .decrypt_inout_detached((&nonce).into(), aad, body.into(), (&tag_arr).into())
    .map_err(|_| Error::Crypto(tag_err))?;
  bump_gcm_iv(iv);
  Ok(())
}

#[inline]
fn chacha_nonce(seq: u32) -> [u8; 12] {
  let mut nonce = [0u8; 12];
  nonce[8..12].copy_from_slice(&seq.to_be_bytes());
  nonce
}

#[inline]
fn bump_gcm_iv(iv: &mut [u8; 12]) {
  let ctr = u64::from_be_bytes([iv[4], iv[5], iv[6], iv[7], iv[8], iv[9], iv[10], iv[11]]);
  iv[4..12].copy_from_slice(&ctr.wrapping_add(1).to_be_bytes());
}
