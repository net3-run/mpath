use ihash::seed::{hash32, hash64, stream};

use crate::error::{Error, Result};

/// Fixed 20-byte obfuscation header: `wire_sid(8) | nonce(8) | tag(4)`.
pub const OBFS_HDR_LEN: usize = 20;

const DOMAIN_SID: u64 = 0x7575_685F_7369_6431;
const DOMAIN_TAG: u64 = 0x7575_685F_7461_6731;
const DOMAIN_SALT: u64 = 0x7575_685F_7361_6C31;
const DOMAIN_MASK: u64 = 0x7575_685F_6D73_6B31;
const DIR_SERVER_BIT: u64 = 1u64 << 63;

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
    dir_bit | ((ctr ^ self.nonce_salt) & !DIR_SERVER_BIT)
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
    let nonce = self.make_nonce(dir_client, ctr);
    let nonce_le = nonce.to_le_bytes();
    let wire_sid = (self.sid ^ hash64(&nonce_le, DOMAIN_MASK)).to_le_bytes();

    let (hdr, body) = buf[..total].split_at_mut(OBFS_HDR_LEN);
    if !body.is_empty() {
      stream(&self.uuid, nonce).xor_keystream(body);
    }
    let tag = hash32(body, self.tag_seed ^ nonce).to_le_bytes();
    hdr[..8].copy_from_slice(&wire_sid);
    hdr[8..16].copy_from_slice(&nonce_le);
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

  /// Verifies session id + integrity tag and de-obfuscates `pkt` in place,
  /// returning the plaintext payload slice `&mut pkt[OBFS_HDR_LEN..]`.
  #[inline]
  pub fn open_in_place<'a>(&self, pkt: &'a mut [u8]) -> Result<&'a mut [u8]> {
    if pkt.len() < OBFS_HDR_LEN {
      return Err(Error::Truncated);
    }
    let wire_sid = u64::from_le_bytes(pkt[..8].try_into().map_err(|_| Error::Truncated)?);
    let nonce_le: [u8; 8] = pkt[8..16].try_into().map_err(|_| Error::Truncated)?;
    let nonce = u64::from_le_bytes(nonce_le);
    let sid = wire_sid ^ hash64(&nonce_le, DOMAIN_MASK);
    if sid != self.sid {
      return Err(Error::BadSession);
    }
    let tag = u32::from_le_bytes(pkt[16..20].try_into().map_err(|_| Error::Truncated)?);
    let body = &mut pkt[OBFS_HDR_LEN..];
    let expected = hash32(body, self.tag_seed ^ nonce);
    if tag != expected {
      return Err(Error::BadTag);
    }
    if !body.is_empty() {
      stream(&self.uuid, nonce).xor_keystream(body);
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
