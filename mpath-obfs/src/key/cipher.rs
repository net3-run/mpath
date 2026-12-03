use aegis::aegis128l::Aegis128L;
use aes_gcm::{
  Aes128Gcm, Aes256Gcm,
  aead::{AeadInOut, KeyInit, Nonce, Tag},
};
use ihash::seed::{hash32, hash64, stream};

use super::{
  AEGIS_TAG_BYTES, DIR_SERVER_BIT, DOMAIN_MASK, DOMAIN_SALT, DOMAIN_SID, DOMAIN_TAG,
  OBFS_AEAD_HDR_LEN, OBFS_HDR_LEN, REPLAY_CTR_MASK, ReplayChecker, ReplayTable, ReplayWindow,
};
use crate::error::{Error, Result};

/// Wire nonce bytes, decoded nonce, and the replay counter when a guard was supplied.
type OpenedHeader = ([u8; 8], u64, Option<u64>);

#[inline]
const fn aead_nonce12(nonce_le: &[u8; 8]) -> [u8; 12] {
  [
    0,
    0,
    0,
    0,
    nonce_le[0],
    nonce_le[1],
    nonce_le[2],
    nonce_le[3],
    nonce_le[4],
    nonce_le[5],
    nonce_le[6],
    nonce_le[7],
  ]
}

/// Expands the unique 8-byte wire counter into the 16-byte AEGIS nonce.
#[inline]
fn aegis_nonce16(nonce_le: &[u8; 8]) -> [u8; 16] {
  let mut out = [0u8; 16];
  out[..8].copy_from_slice(nonce_le);
  out
}

/// Per-session obfuscation key derived from a 16-byte UUID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObfsKey {
  uuid: [u8; 16],
  sid: u64,
  tag_seed: u64,
  nonce_salt: u64,
}

impl ObfsKey {
  /// Derives session routing id, tag seed, and nonce salt from raw 16-byte UUID bytes.
  #[must_use]
  pub fn from_uuid(uuid: [u8; 16]) -> Self {
    let sid = hash64(&uuid, DOMAIN_SID);
    let tag_seed = hash64(&uuid, DOMAIN_TAG);
    let nonce_salt = hash64(&uuid, DOMAIN_SALT);
    Self {
      uuid,
      sid,
      tag_seed,
      nonce_salt,
    }
  }

  /// Builds a cached `Aes128Gcm` cipher from this key's 16-byte UUID.
  #[must_use]
  pub fn aead_cipher(&self) -> Aes128Gcm {
    Aes128Gcm::new((&self.uuid).into())
  }

  /// Raw 16-byte UUID backing this key.
  #[must_use]
  #[inline]
  pub const fn uuid(&self) -> &[u8; 16] {
    &self.uuid
  }

  /// Deterministic 64-bit session identifier used by shared-port demuxers.
  #[must_use]
  #[inline]
  pub const fn session_id(&self) -> u64 {
    self.sid
  }

  /// Recovers the 64-bit session identifier from an obfuscated packet header in O(1).
  #[must_use]
  #[inline]
  pub fn peek_session_id(pkt: &[u8]) -> Option<u64> {
    if pkt.len() < OBFS_HDR_LEN {
      return None;
    }
    let wire_sid = u64::from_le_bytes(pkt[..8].try_into().ok()?);
    let mask = hash64(&pkt[8..16], DOMAIN_MASK);
    Some(wire_sid ^ mask)
  }

  #[inline]
  const fn make_nonce(&self, dir_client: bool, ctr: u64) -> u64 {
    let dir_bit = if dir_client { 0 } else { DIR_SERVER_BIT };
    dir_bit | ((ctr ^ self.nonce_salt) & REPLAY_CTR_MASK)
  }

  #[inline]
  const fn parse_nonce(&self, nonce: u64) -> (bool, u64) {
    let from_client = (nonce & DIR_SERVER_BIT) == 0;
    let ctr = (nonce ^ self.nonce_salt) & REPLAY_CTR_MASK;
    (from_client, ctr)
  }

  /// Extracts `(from_client, counter)` from a verified packet's 8-byte wire nonce.
  #[must_use]
  #[inline]
  pub fn extract_nonce_ctr(&self, pkt: &[u8]) -> Option<(bool, u64)> {
    let raw: [u8; 8] = pkt.get(8..16)?.try_into().ok()?;
    Some(self.parse_nonce(u64::from_le_bytes(raw)))
  }

  #[inline]
  fn write_wire_prefix(&self, dir_client: bool, ctr: u64, prefix: &mut [u8]) -> (u64, [u8; 8]) {
    let nonce = self.make_nonce(dir_client, ctr);
    let nonce_le = nonce.to_le_bytes();
    let wire_sid = (self.sid ^ hash64(&nonce_le, DOMAIN_MASK)).to_le_bytes();
    prefix[..8].copy_from_slice(&wire_sid);
    prefix[8..16].copy_from_slice(&nonce_le);
    (nonce, nonce_le)
  }

  /// Seals plaintext located at `buf[OBFS_HDR_LEN..OBFS_HDR_LEN + payload_len]` in place,
  /// writing the 20-byte obfuscated header into `buf[..OBFS_HDR_LEN]`.
  #[inline]
  pub fn seal_in_place(
    &self,
    dir_client: bool,
    ctr: u64,
    buf: &mut [u8],
    payload_len: usize,
  ) -> Result<usize> {
    let total = OBFS_HDR_LEN
      .checked_add(payload_len)
      .ok_or(Error::BufferTooSmall)?;
    if buf.len() < total {
      return Err(Error::BufferTooSmall);
    }
    let (hdr, body) = buf[..total].split_at_mut(OBFS_HDR_LEN);
    let (nonce, _) = self.write_wire_prefix(dir_client, ctr, hdr);
    if !body.is_empty() {
      stream(&self.uuid, nonce).xor_keystream(body);
    }
    let tag = hash32(body, self.tag_seed ^ nonce).to_le_bytes();
    hdr[16..20].copy_from_slice(&tag);
    Ok(total)
  }

  /// Copies `payload` into `out[OBFS_HDR_LEN..]` and seals it in one pass.
  #[inline]
  pub fn seal_into(
    &self,
    dir_client: bool,
    ctr: u64,
    payload: &[u8],
    out: &mut [u8],
  ) -> Result<usize> {
    let total = OBFS_HDR_LEN
      .checked_add(payload.len())
      .ok_or(Error::BufferTooSmall)?;
    if out.len() < total {
      return Err(Error::BufferTooSmall);
    }
    out[OBFS_HDR_LEN..total].copy_from_slice(payload);
    self.seal_in_place(dir_client, ctr, out, payload.len())
  }

  /// Single-pass AES-128-GCM seal in place over `buf[OBFS_AEAD_HDR_LEN..OBFS_AEAD_HDR_LEN + payload_len]`.
  #[inline]
  pub fn seal_aead_in_place(
    &self,
    cipher: &Aes128Gcm,
    dir_client: bool,
    ctr: u64,
    buf: &mut [u8],
    payload_len: usize,
  ) -> Result<usize> {
    self.seal_gcm_in_place(cipher, dir_client, ctr, buf, payload_len)
  }

  /// Single-pass AES-256-GCM seal in place over `buf[OBFS_AEAD_HDR_LEN..OBFS_AEAD_HDR_LEN + payload_len]`.
  #[inline]
  pub fn seal_aead256_in_place(
    &self,
    cipher: &Aes256Gcm,
    dir_client: bool,
    ctr: u64,
    buf: &mut [u8],
    payload_len: usize,
  ) -> Result<usize> {
    self.seal_gcm_in_place(cipher, dir_client, ctr, buf, payload_len)
  }

  #[inline]
  fn seal_gcm_in_place<C: AeadInOut>(
    &self,
    cipher: &C,
    dir_client: bool,
    ctr: u64,
    buf: &mut [u8],
    payload_len: usize,
  ) -> Result<usize>
  where
    for<'k> &'k Nonce<C>: From<&'k [u8; 12]>,
  {
    let total = OBFS_AEAD_HDR_LEN
      .checked_add(payload_len)
      .ok_or(Error::BufferTooSmall)?;
    if buf.len() < total {
      return Err(Error::BufferTooSmall);
    }
    let (hdr, body) = buf[..total].split_at_mut(OBFS_AEAD_HDR_LEN);
    let (_, nonce_le) = self.write_wire_prefix(dir_client, ctr, hdr);
    let gcm_nonce = aead_nonce12(&nonce_le);
    let tag = cipher
      .encrypt_inout_detached((&gcm_nonce).into(), &hdr[..16], body.into())
      .map_err(|_| Error::BadTag)?;
    hdr[16..32].copy_from_slice(tag.as_slice());
    Ok(total)
  }

  /// Single-pass AEGIS-128L seal in place over `buf[OBFS_AEAD_HDR_LEN..]`.
  #[inline]
  pub fn seal_aegis_in_place(
    &self,
    dir_client: bool,
    ctr: u64,
    buf: &mut [u8],
    payload_len: usize,
  ) -> Result<usize> {
    let total = OBFS_AEAD_HDR_LEN
      .checked_add(payload_len)
      .ok_or(Error::BufferTooSmall)?;
    if buf.len() < total {
      return Err(Error::BufferTooSmall);
    }
    let (hdr, body) = buf[..total].split_at_mut(OBFS_AEAD_HDR_LEN);
    let (_, nonce_le) = self.write_wire_prefix(dir_client, ctr, hdr);
    let cipher = Aegis128L::<AEGIS_TAG_BYTES>::new(&self.uuid, &aegis_nonce16(&nonce_le));
    let tag = cipher.encrypt_in_place(body, &hdr[..16]);
    hdr[16..32].copy_from_slice(&tag);
    Ok(total)
  }

  /// Verifies session id + integrity tag and de-obfuscates `pkt` in place,
  /// returning the plaintext payload slice `&mut pkt[OBFS_HDR_LEN..]`.
  #[inline]
  pub fn open_in_place<'a>(&self, pkt: &'a mut [u8]) -> Result<&'a mut [u8]> {
    self.open_in_place_inner(pkt, None::<(bool, &mut ReplayWindow)>)
  }

  /// Verifies session id, direction bit, tag, and sliding replay window before decrypting.
  #[inline]
  pub fn open_in_place_checked<'a>(
    &self,
    pkt: &'a mut [u8],
    expect_client: bool,
    replay: &mut ReplayWindow,
  ) -> Result<&'a mut [u8]> {
    self.open_in_place_inner(pkt, Some((expect_client, replay)))
  }

  /// Verifies session id, direction bit, tag, and the multi-path replay table
  /// before decrypting. Servers accept client-roamed sender ids through one table.
  #[inline]
  pub fn open_in_place_table<'a>(
    &self,
    pkt: &'a mut [u8],
    expect_client: bool,
    replay: &mut ReplayTable,
  ) -> Result<&'a mut [u8]> {
    self.open_in_place_inner(pkt, Some((expect_client, replay)))
  }

  /// Verifies session id, direction bit, tag, and multi-sender replay table before decrypting.
  #[inline]
  pub(crate) fn open_in_place_with_guard<'a, G: ReplayChecker>(
    &self,
    pkt: &'a mut [u8],
    guard: Option<(bool, &mut G)>,
  ) -> Result<&'a mut [u8]> {
    self.open_in_place_inner(pkt, guard)
  }

  #[inline]
  fn verify_sid_dir_fresh<G: ReplayChecker>(
    &self,
    pkt: &[u8],
    hdr_len: usize,
    guard: Option<&(bool, &mut G)>,
  ) -> Result<OpenedHeader> {
    if pkt.len() < hdr_len {
      return Err(Error::Truncated);
    }
    let wire_sid = u64::from_le_bytes(pkt[..8].try_into().map_err(|_| Error::Truncated)?);
    let nonce_le: [u8; 8] = pkt[8..16].try_into().map_err(|_| Error::Truncated)?;
    let nonce = u64::from_le_bytes(nonce_le);
    let sid = wire_sid ^ hash64(&nonce_le, DOMAIN_MASK);
    if sid != self.sid {
      return Err(Error::BadSession);
    }
    let ctr = if let Some((expect_client, replay)) = guard {
      let (from_client, ctr) = self.parse_nonce(nonce);
      if from_client != *expect_client {
        return Err(Error::BadSession);
      }
      if !replay.peek_fresh(ctr) {
        return Err(Error::Replay);
      }
      Some(ctr)
    } else {
      None
    };
    Ok((nonce_le, nonce, ctr))
  }

  #[inline]
  fn open_in_place_inner<'a, G: ReplayChecker>(
    &self,
    pkt: &'a mut [u8],
    guard: Option<(bool, &mut G)>,
  ) -> Result<&'a mut [u8]> {
    let (_, nonce, ctr) = self.verify_sid_dir_fresh(pkt, OBFS_HDR_LEN, guard.as_ref())?;
    let tag = u32::from_le_bytes(pkt[16..20].try_into().map_err(|_| Error::Truncated)?);
    let body = &mut pkt[OBFS_HDR_LEN..];
    let expected = hash32(body, self.tag_seed ^ nonce);
    if tag != expected {
      return Err(Error::BadTag);
    }
    if let (Some(ctr), Some((_, replay))) = (ctr, guard) {
      replay.commit(ctr);
    }
    if !body.is_empty() {
      stream(&self.uuid, nonce).xor_keystream(body);
    }
    Ok(body)
  }

  /// Single-pass AES-128-GCM verification + decryption in place, returning `&mut pkt[OBFS_AEAD_HDR_LEN..]`.
  #[inline]
  pub fn open_aead_in_place<'a>(
    &self,
    cipher: &Aes128Gcm,
    pkt: &'a mut [u8],
    guard: Option<(bool, &mut ReplayWindow)>,
  ) -> Result<&'a mut [u8]> {
    self.open_gcm_in_place(cipher, pkt, guard)
  }

  /// Single-pass AES-256-GCM verification + decryption in place with multi-sender anti-replay.
  #[inline]
  pub fn open_aead256_in_place<'a>(
    &self,
    cipher: &Aes256Gcm,
    pkt: &'a mut [u8],
    guard: Option<(bool, &mut ReplayTable)>,
  ) -> Result<&'a mut [u8]> {
    self.open_gcm_in_place(cipher, pkt, guard)
  }

  #[inline]
  pub(crate) fn open_gcm_in_place<'a, C: AeadInOut, G: ReplayChecker>(
    &self,
    cipher: &C,
    pkt: &'a mut [u8],
    guard: Option<(bool, &mut G)>,
  ) -> Result<&'a mut [u8]>
  where
    for<'k> &'k Nonce<C>: From<&'k [u8; 12]>,
    for<'k> &'k Tag<C>: From<&'k [u8; 16]>,
  {
    let (nonce_le, _, ctr) = self.verify_sid_dir_fresh(pkt, OBFS_AEAD_HDR_LEN, guard.as_ref())?;
    let (hdr, body) = pkt.split_at_mut(OBFS_AEAD_HDR_LEN);
    let tag: [u8; 16] = hdr[16..32].try_into().map_err(|_| Error::Truncated)?;
    let gcm_nonce = aead_nonce12(&nonce_le);
    cipher
      .decrypt_inout_detached((&gcm_nonce).into(), &hdr[..16], body.into(), (&tag).into())
      .map_err(|_| Error::BadTag)?;
    if let (Some(ctr), Some((_, replay))) = (ctr, guard) {
      replay.commit(ctr);
    }
    Ok(body)
  }

  /// Verifies and decrypts an AEGIS-128L packet in place with multi-sender anti-replay.
  #[inline]
  pub fn open_aegis_in_place<'a>(
    &self,
    pkt: &'a mut [u8],
    guard: Option<(bool, &mut ReplayTable)>,
  ) -> Result<&'a mut [u8]> {
    self.open_aegis_with_guard(pkt, guard)
  }

  #[inline]
  pub(crate) fn open_aegis_with_guard<'a, G: ReplayChecker>(
    &self,
    pkt: &'a mut [u8],
    guard: Option<(bool, &mut G)>,
  ) -> Result<&'a mut [u8]> {
    let (nonce_le, _, ctr) = self.verify_sid_dir_fresh(pkt, OBFS_AEAD_HDR_LEN, guard.as_ref())?;
    let (hdr, body) = pkt.split_at_mut(OBFS_AEAD_HDR_LEN);
    let tag: [u8; AEGIS_TAG_BYTES] = hdr[16..32].try_into().map_err(|_| Error::Truncated)?;
    let cipher = Aegis128L::<AEGIS_TAG_BYTES>::new(&self.uuid, &aegis_nonce16(&nonce_le));
    cipher
      .decrypt_in_place(body, &tag, &hdr[..16])
      .map_err(|_| Error::BadTag)?;
    if let (Some(ctr), Some((_, replay))) = (ctr, guard) {
      replay.commit(ctr);
    }
    Ok(body)
  }

  /// Verifies `pkt` without keeping header bytes, shifting plaintext to `pkt[..plain_len]`.
  #[inline]
  pub fn open_shift(&self, pkt: &mut [u8]) -> Result<usize> {
    let plain_len = self.open_in_place(pkt)?.len();
    pkt.copy_within(OBFS_HDR_LEN..OBFS_HDR_LEN + plain_len, 0);
    Ok(plain_len)
  }
}
