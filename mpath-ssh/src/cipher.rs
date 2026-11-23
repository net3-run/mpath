use aes_gcm::{
  Aes128Gcm, Aes256Gcm,
  aead::{AeadInPlace, KeyInit},
};
use chacha20::{
  ChaCha20, Key as ChaChaKey, Nonce as ChaChaNonce,
  cipher::{KeyIvInit, StreamCipher, StreamCipherSeek},
};
use poly1305::{Key as PolyKey, Poly1305};
use subtle::ConstantTimeEq;
use zeroize::Zeroize;

use crate::{Error, Result};

const CHACHA_KEY_LEN: usize = 32;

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

/// Active per-direction AEAD cipher state maintaining sequence / GCM IV state.
#[derive(Clone)]
pub(crate) enum CipherState {
  None,
  ChaCha20Poly1305 {
    k2: [u8; CHACHA_KEY_LEN],
    k1: [u8; CHACHA_KEY_LEN],
  },
  Aes256Gcm {
    key: [u8; 32],
    iv: [u8; 12],
  },
  Aes128Gcm {
    key: [u8; 16],
    iv: [u8; 12],
  },
}

impl Drop for CipherState {
  fn drop(&mut self) {
    match self {
      Self::None => {}
      Self::ChaCha20Poly1305 { k2, k1 } => {
        k2.zeroize();
        k1.zeroize();
      }
      Self::Aes256Gcm { key, iv } => {
        key.zeroize();
        iv.zeroize();
      }
      Self::Aes128Gcm { key, iv } => {
        key.zeroize();
        iv.zeroize();
      }
    }
  }
}

impl CipherState {
  pub(crate) fn from_kex(kind: CipherKind, iv: &[u8], key: &[u8]) -> Result<Self> {
    match kind {
      CipherKind::None => Ok(Self::None),
      CipherKind::ChaCha20Poly1305 => {
        if key.len() < 64 {
          return Err(Error::Crypto("chacha20 key too short"));
        }
        let mut k2 = [0u8; CHACHA_KEY_LEN];
        let mut k1 = [0u8; CHACHA_KEY_LEN];
        k2.copy_from_slice(&key[..32]);
        k1.copy_from_slice(&key[32..64]);
        Ok(Self::ChaCha20Poly1305 { k2, k1 })
      }
      CipherKind::Aes256Gcm => {
        if key.len() < 32 || iv.len() < 12 {
          return Err(Error::Crypto("aes256-gcm key/iv too short"));
        }
        let mut k = [0u8; 32];
        let mut v = [0u8; 12];
        k.copy_from_slice(&key[..32]);
        v.copy_from_slice(&iv[..12]);
        Ok(Self::Aes256Gcm { key: k, iv: v })
      }
      CipherKind::Aes128Gcm => {
        if key.len() < 16 || iv.len() < 12 {
          return Err(Error::Crypto("aes128-gcm key/iv too short"));
        }
        let mut k = [0u8; 16];
        let mut v = [0u8; 12];
        k.copy_from_slice(&key[..16]);
        v.copy_from_slice(&iv[..12]);
        Ok(Self::Aes128Gcm { key: k, iv: v })
      }
    }
  }

  #[must_use]
  pub(crate) const fn kind(&self) -> CipherKind {
    match self {
      Self::None => CipherKind::None,
      Self::ChaCha20Poly1305 { .. } => CipherKind::ChaCha20Poly1305,
      Self::Aes256Gcm { .. } => CipherKind::Aes256Gcm,
      Self::Aes128Gcm { .. } => CipherKind::Aes128Gcm,
    }
  }

  /// Encrypts one padded SSH payload (`pad_len || payload || padding`) into a full wire packet.
  pub(crate) fn seal_packet(&mut self, seq: u32, payload: &[u8]) -> Result<Vec<u8>> {
    let align = self.kind().block_size();
    let base_len = 1 + payload.len();
    // Minimum padding length is 4, and (for AEAD encrypting only body, not 4-byte length)
    // padded body length must align cleanly. For `None`, `4 + base_len + pad` aligns to 8.
    let unpadded = if self.kind().tag_len() == 0 {
      4 + base_len
    } else {
      base_len
    };
    let mut pad_len = align - (unpadded % align);
    if pad_len < 4 {
      pad_len += align;
    }
    let body_len = base_len + pad_len;
    let body_u32 =
      u32::try_from(body_len).map_err(|_| Error::Protocol("packet too large".into()))?;

    // Padding is at most `block_size + 3` (19) bytes, so a stack buffer avoids an allocation.
    let mut pad_buf = [0u8; 32];
    let pad = pad_buf
      .get_mut(..pad_len)
      .ok_or_else(|| Error::Protocol("padding overflow".into()))?;
    if self.kind() != CipherKind::None {
      getrandom::fill(pad).map_err(|_| Error::Crypto("getrandom pad"))?;
    }

    let mut packet = Vec::with_capacity(4 + body_len + self.kind().tag_len());
    packet.extend_from_slice(&body_u32.to_be_bytes());
    packet.push(u8::try_from(pad_len).map_err(|_| Error::Protocol("padding overflow".into()))?);
    packet.extend_from_slice(payload);
    packet.extend_from_slice(pad);

    match self {
      Self::None => Ok(packet),
      Self::ChaCha20Poly1305 { k2, k1 } => {
        let nonce = chacha_nonce(seq);
        let (len_bytes, body_bytes) = packet.split_at_mut(4);
        ChaCha20::new(ChaChaKey::from_slice(k1), ChaChaNonce::from_slice(&nonce))
          .apply_keystream(len_bytes);
        let mut main = ChaCha20::new(ChaChaKey::from_slice(k2), ChaChaNonce::from_slice(&nonce));
        let mut poly_key = PolyKey::default();
        main.apply_keystream(&mut poly_key);
        main.seek(64);
        main.apply_keystream(body_bytes);
        let mac = Poly1305::new(&poly_key);
        let tag = mac.compute_unpadded(&packet);
        packet.extend_from_slice(tag.as_slice());
        Ok(packet)
      }
      Self::Aes256Gcm { key, iv } => {
        let nonce = *iv;
        bump_gcm_iv(iv);
        let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| Error::Crypto("aes256 key"))?;
        let (aad, body) = packet.split_at_mut(4);
        let tag = cipher
          .encrypt_in_place_detached((&nonce).into(), aad, body)
          .map_err(|_| Error::Crypto("aes256-gcm encrypt"))?;
        packet.extend_from_slice(tag.as_slice());
        Ok(packet)
      }
      Self::Aes128Gcm { key, iv } => {
        let nonce = *iv;
        bump_gcm_iv(iv);
        let cipher = Aes128Gcm::new_from_slice(key).map_err(|_| Error::Crypto("aes128 key"))?;
        let (aad, body) = packet.split_at_mut(4);
        let tag = cipher
          .encrypt_in_place_detached((&nonce).into(), aad, body)
          .map_err(|_| Error::Crypto("aes128-gcm encrypt"))?;
        packet.extend_from_slice(tag.as_slice());
        Ok(packet)
      }
    }
  }

  /// Decrypts the 4-byte wire length prefix without mutating key/IV state.
  pub(crate) fn peek_packet_len(&self, seq: u32, enc_len: [u8; 4]) -> Result<usize> {
    let raw = match self {
      Self::None | Self::Aes256Gcm { .. } | Self::Aes128Gcm { .. } => enc_len,
      Self::ChaCha20Poly1305 { k1, .. } => {
        let mut len_buf = enc_len;
        let nonce = chacha_nonce(seq);
        ChaCha20::new(ChaChaKey::from_slice(k1), ChaChaNonce::from_slice(&nonce))
          .apply_keystream(&mut len_buf);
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
    let tag_len = self.kind().tag_len();
    if frame.len() < 4 + tag_len {
      return Err(Error::Protocol("truncated ssh frame".into()));
    }
    let body_end = frame.len() - tag_len;
    match self {
      Self::None => {}
      Self::ChaCha20Poly1305 { k2, .. } => {
        let nonce = chacha_nonce(seq);
        let mut main = ChaCha20::new(ChaChaKey::from_slice(k2), ChaChaNonce::from_slice(&nonce));
        let mut poly_key = PolyKey::default();
        main.apply_keystream(&mut poly_key);
        let expected_tag = Poly1305::new(&poly_key).compute_unpadded(&frame[..body_end]);
        let actual_tag = &frame[body_end..];
        if expected_tag.as_slice().ct_eq(actual_tag).unwrap_u8() != 1 {
          return Err(Error::Crypto("chacha20-poly1305 tag mismatch"));
        }
        main.seek(64);
        main.apply_keystream(&mut frame[4..body_end]);
      }
      Self::Aes256Gcm { key, iv } => {
        let nonce = *iv;
        bump_gcm_iv(iv);
        let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| Error::Crypto("aes256 key"))?;
        let (msg_part, tag_part) = frame.split_at_mut(body_end);
        let (aad, body) = msg_part.split_at_mut(4);
        let tag_arr: [u8; 16] = tag_part
          .try_into()
          .map_err(|_| Error::Crypto("aes256-gcm tag len"))?;
        cipher
          .decrypt_in_place_detached((&nonce).into(), aad, body, (&tag_arr).into())
          .map_err(|_| Error::Crypto("aes256-gcm tag mismatch"))?;
      }
      Self::Aes128Gcm { key, iv } => {
        let nonce = *iv;
        bump_gcm_iv(iv);
        let cipher = Aes128Gcm::new_from_slice(key).map_err(|_| Error::Crypto("aes128 key"))?;
        let (msg_part, tag_part) = frame.split_at_mut(body_end);
        let (aad, body) = msg_part.split_at_mut(4);
        let tag_arr: [u8; 16] = tag_part
          .try_into()
          .map_err(|_| Error::Crypto("aes128-gcm tag len"))?;
        cipher
          .decrypt_in_place_detached((&nonce).into(), aad, body, (&tag_arr).into())
          .map_err(|_| Error::Crypto("aes128-gcm tag mismatch"))?;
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
    if aligned_len % self.kind().block_size() != 0 {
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
