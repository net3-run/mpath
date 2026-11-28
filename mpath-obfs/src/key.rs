use aegis::aegis128l::Aegis128L;
use aes_gcm::{
  Aes128Gcm, Aes256Gcm,
  aead::{AeadInOut, KeyInit, Nonce, Tag},
};
use ihash::seed::{hash32, hash64, stream};

use crate::error::{Error, Result};

/// Fixed 20-byte obfuscation header (`ihash` mode): `wire_sid(8) | nonce(8) | tag(4)`.
pub const OBFS_HDR_LEN: usize = 20;
/// Fixed 32-byte authenticated encryption header (AEAD mode): `wire_sid(8) | nonce(8) | gcm_tag(16)`.
pub const OBFS_AEAD_HDR_LEN: usize = 32;
/// Bit width of the per-sender sequence counter inside the 63-bit counter space.
pub const SENDER_SEQ_BITS: u32 = 40;
/// Mask extracting the lower 40-bit per-sender packet sequence number.
pub const SENDER_SEQ_MASK: u64 = (1u64 << SENDER_SEQ_BITS) - 1;

const DOMAIN_SID: u64 = 0x7575_685F_7369_6431;
const DOMAIN_TAG: u64 = 0x7575_685F_7461_6731;
const DOMAIN_SALT: u64 = 0x7575_685F_7361_6C31;
const DOMAIN_MASK: u64 = 0x7575_685F_6D73_6B31;
const DIR_SERVER_BIT: u64 = 1u64 << 63;
const REPLAY_CTR_MASK: u64 = !DIR_SERVER_BIT;
/// Width of the RFC 6479 sliding replay bitmap.
pub const REPLAY_WIN_BITS: u32 = 2048;
const REPLAY_WIN_WORD_CNT: usize = (REPLAY_WIN_BITS / 64) as usize;
/// Default sender slots for a link that only ever hears one peer.
const REPLAY_SLOT_MIN: usize = 8;
/// Hard ceiling keeps the index slot id (and its memory) bounded.
const REPLAY_SLOT_MAX: usize = 256;
const REPLAY_INDEX_EMPTY: u16 = u16::MAX;

/// Packet protection mode offered by [`crate::ObfsLink`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ObfsMode {
  /// Ultra-fast keyed `ihash` stream + 32-bit integrity tag (20B header).
  #[default]
  Ihash,
  /// Single-pass hardware AES-128-GCM AEAD over payload with 16-byte header AAD (32B header).
  Aes128Gcm,
  /// Directional AES-256-GCM AEAD over payload with 16-byte header AAD (32B header).
  Aes256Gcm,
  /// AEGIS-128L single-pass AEAD (AES rounds only, no GHASH) with 16-byte header AAD.
  Aegis128L,
}

/// AEGIS-128L authentication tag width used on the wire.
const AEGIS_TAG_BYTES: usize = 16;

/// RFC 6479 2048-bit sliding anti-replay bitmap for monotonic `63`-bit counters.
///
/// A 2048-packet window absorbs the reordering a 44-segment GRO batch, multipath
/// jitter and a 1 Gbps+ path can produce without dropping legitimate packets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplayWindow {
  max_ctr: u64,
  bitmap: [u64; REPLAY_WIN_WORD_CNT],
  init: bool,
}

impl Default for ReplayWindow {
  fn default() -> Self {
    Self::new()
  }
}

impl ReplayWindow {
  #[must_use]
  pub const fn new() -> Self {
    Self {
      max_ctr: 0,
      bitmap: [0; REPLAY_WIN_WORD_CNT],
      init: false,
    }
  }

  /// Returns whether `ctr` is fresh without mutating the window, so a stale
  /// replay can be rejected before paying for AEAD verification.
  #[must_use]
  #[inline]
  pub fn peek_fresh(&self, ctr: u64) -> bool {
    let ctr = ctr & REPLAY_CTR_MASK;
    if !self.init {
      return true;
    }
    if ctr > self.max_ctr {
      return true;
    }
    let diff = self.max_ctr - ctr;
    if diff >= u64::from(REPLAY_WIN_BITS) {
      return false;
    }
    let idx = (diff / 64) as usize;
    (self.bitmap[idx] & (1u64 << (diff % 64))) == 0
  }

  /// Commits a counter that passed [`Self::peek_fresh`] into the sliding bitmap.
  #[inline]
  pub fn commit(&mut self, ctr: u64) {
    let ctr = ctr & REPLAY_CTR_MASK;
    if !self.init {
      self.init = true;
      self.max_ctr = ctr;
      self.bitmap = [0; REPLAY_WIN_WORD_CNT];
      self.bitmap[0] = 1;
      return;
    }
    if ctr > self.max_ctr {
      let shift = (ctr - self.max_ctr) as usize;
      if shift >= REPLAY_WIN_BITS as usize {
        self.bitmap.fill(0);
      } else {
        let word = shift / 64;
        let bit = (shift % 64) as u32;
        if bit == 0 {
          for idx in (word..REPLAY_WIN_WORD_CNT).rev() {
            self.bitmap[idx] = self.bitmap[idx - word];
          }
        } else {
          for idx in (word..REPLAY_WIN_WORD_CNT).rev() {
            let hi = self.bitmap[idx - word];
            let lo = if idx > word {
              self.bitmap[idx - word - 1]
            } else {
              0
            };
            self.bitmap[idx] = (hi << bit) | (lo >> (64 - bit));
          }
        }
        self.bitmap[..word].fill(0);
      }
      self.max_ctr = ctr;
      self.bitmap[0] |= 1;
      return;
    }
    let diff = self.max_ctr - ctr;
    if diff < u64::from(REPLAY_WIN_BITS) {
      self.bitmap[(diff / 64) as usize] |= 1u64 << (diff % 64);
    }
  }

  /// Accepts `ctr` only if fresh and updates the bitmap in one step.
  #[inline]
  pub fn check_and_accept(&mut self, ctr: u64) -> bool {
    if !self.peek_fresh(ctr) {
      return false;
    }
    self.commit(ctr);
    true
  }
}

#[derive(Clone, Copy, Debug)]
struct ReplaySlot {
  sender_id: u32,
  last_tick: u64,
  win: ReplayWindow,
}

/// Multi-sender sliding anti-replay table with a configurable sender capacity
/// (`23`-bit `sender_id` in bits `[62..40]` and `40`-bit sequence in `[39..0]`)
/// with LRU eviction so active paths are never displaced by stale probes.
#[derive(Clone, Debug)]
pub struct ReplayTable {
  slot_li: Vec<Option<ReplaySlot>>,
  /// `slot_li` index, or [`REPLAY_INDEX_EMPTY`]; keyed by a hash of `sender_id`
  /// so the per-packet lookup stays O(1).
  index: Vec<u16>,
  tick: u64,
}

impl Default for ReplayTable {
  fn default() -> Self {
    Self::new()
  }
}

impl ReplayTable {
  #[must_use]
  pub fn new() -> Self {
    Self::with_capacity(REPLAY_SLOT_MIN)
  }

  /// Builds a table with room for at least `sender_cnt` concurrent senders.
  /// A server that starts small can grow on demand up to the hard ceiling.
  #[must_use]
  pub fn with_capacity(sender_cnt: usize) -> Self {
    let slot_cnt = sender_cnt.clamp(1, REPLAY_SLOT_MAX).next_power_of_two();
    Self {
      slot_li: vec![None; slot_cnt],
      index: vec![REPLAY_INDEX_EMPTY; slot_cnt * 2],
      tick: 0,
    }
  }

  #[inline]
  fn bucket(sender_id: u32, len: usize) -> usize {
    (sender_id.wrapping_mul(0x9E37_79B1) >> 16) as usize & (len - 1)
  }

  #[inline]
  fn index_get(&self, idx: usize) -> Option<usize> {
    let slot = self.index[idx];
    (slot != REPLAY_INDEX_EMPTY).then_some(usize::from(slot))
  }

  #[inline]
  fn find_slot(&self, sender_id: u32) -> Option<usize> {
    let mut idx = Self::bucket(sender_id, self.index.len());
    for _ in 0..self.index.len() {
      let slot_idx = self.index_get(idx)?;
      if self.slot_li[slot_idx].is_some_and(|slot| slot.sender_id == sender_id) {
        return Some(slot_idx);
      }
      idx = (idx + 1) & (self.index.len() - 1);
    }
    None
  }

  fn index_insert(&mut self, slot_idx: usize, sender_id: u32) {
    let mut idx = Self::bucket(sender_id, self.index.len());
    while self.index_get(idx).is_some() {
      idx = (idx + 1) & (self.index.len() - 1);
    }
    self.index[idx] = slot_idx as u16;
  }

  fn rebuild_index(&mut self) {
    self.index.fill(REPLAY_INDEX_EMPTY);
    for slot_idx in 0..self.slot_li.len() {
      if let Some(slot) = self.slot_li[slot_idx] {
        self.index_insert(slot_idx, slot.sender_id);
      }
    }
  }

  /// Doubles the slot capacity, rehashing the live senders and returning the
  /// first free slot. `None` at the hard ceiling, where [`Self::commit`] falls
  /// back to LRU eviction.
  fn grow(&mut self) -> Option<usize> {
    if self.slot_li.len() >= REPLAY_SLOT_MAX {
      return None;
    }
    let mut next = Self::with_capacity(self.slot_li.len() * 2);
    next.tick = self.tick;
    for slot in self.slot_li.iter().flatten() {
      let idx = next.slot_li.iter().position(Option::is_none)?;
      next.slot_li[idx] = Some(*slot);
      next.index_insert(idx, slot.sender_id);
    }
    let free = next.slot_li.iter().position(Option::is_none)?;
    *self = next;
    Some(free)
  }

  /// Returns whether `ctr` looks fresh for its `sender_id` without committing.
  #[must_use]
  #[inline]
  pub fn peek_fresh(&self, ctr: u64) -> bool {
    let masked = ctr & REPLAY_CTR_MASK;
    let sender_id = (masked >> SENDER_SEQ_BITS) as u32;
    let seq = masked & SENDER_SEQ_MASK;
    self
      .find_slot(sender_id)
      .and_then(|idx| self.slot_li[idx])
      .is_none_or(|slot| slot.win.peek_fresh(seq))
  }

  /// Commits a counter that passed [`Self::peek_fresh`], inserting a slot when needed.
  #[inline]
  pub fn commit(&mut self, ctr: u64) {
    let masked = ctr & REPLAY_CTR_MASK;
    let sender_id = (masked >> SENDER_SEQ_BITS) as u32;
    let seq = masked & SENDER_SEQ_MASK;
    self.tick = self.tick.wrapping_add(1);

    if let Some(idx) = self.find_slot(sender_id)
      && let Some(slot) = self.slot_li[idx].as_mut()
    {
      slot.last_tick = self.tick;
      slot.win.commit(seq);
      return;
    }

    let insert_idx = if let Some(idx) = self.slot_li.iter().position(Option::is_none) {
      idx
    } else if let Some(idx) = self.grow() {
      idx
    } else {
      let oldest = self
        .slot_li
        .iter()
        .enumerate()
        .filter_map(|(idx, slot)| slot.map(|slot| (idx, slot.last_tick)))
        .min_by_key(|&(_, tick)| tick)
        .map_or(0, |(idx, _)| idx);
      self.slot_li[oldest] = None;
      self.rebuild_index();
      oldest
    };
    let mut win = ReplayWindow::new();
    win.commit(seq);
    self.slot_li[insert_idx] = Some(ReplaySlot {
      sender_id,
      last_tick: self.tick,
      win,
    });
    self.index_insert(insert_idx, sender_id);
  }

  /// Accepts `ctr` only if strictly fresh inside the matching `sender_id` window.
  #[inline]
  pub fn check_and_accept(&mut self, ctr: u64) -> bool {
    if !self.peek_fresh(ctr) {
      return false;
    }
    self.commit(ctr);
    true
  }
}

pub(crate) trait ReplayChecker {
  fn peek_fresh(&self, ctr: u64) -> bool;

  fn commit(&mut self, ctr: u64);
}

impl ReplayChecker for ReplayWindow {
  #[inline]
  fn peek_fresh(&self, ctr: u64) -> bool {
    Self::peek_fresh(self, ctr)
  }

  #[inline]
  fn commit(&mut self, ctr: u64) {
    Self::commit(self, ctr);
  }
}

impl ReplayChecker for ReplayTable {
  #[inline]
  fn peek_fresh(&self, ctr: u64) -> bool {
    Self::peek_fresh(self, ctr)
  }

  #[inline]
  fn commit(&mut self, ctr: u64) {
    Self::commit(self, ctr);
  }
}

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

  /// Verifies session id, direction bit, tag, and 64-bit sliding replay window before decrypting.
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
  fn verify_sid_and_dir(
    &self,
    pkt: &[u8],
    hdr_len: usize,
    expect_client: Option<bool>,
  ) -> Result<([u8; 8], u64)> {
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
    if let Some(ec) = expect_client {
      let (from_client, _) = self.parse_nonce(nonce);
      if from_client != ec {
        return Err(Error::BadSession);
      }
    }
    Ok((nonce_le, nonce))
  }

  #[inline]
  fn open_in_place_inner<'a, G: ReplayChecker>(
    &self,
    pkt: &'a mut [u8],
    guard: Option<(bool, &mut G)>,
  ) -> Result<&'a mut [u8]> {
    let (_, nonce) =
      self.verify_sid_and_dir(pkt, OBFS_HDR_LEN, guard.as_ref().map(|(ec, _)| *ec))?;
    let ctr = guard.as_ref().map(|(..)| self.parse_nonce(nonce).1);
    if let (Some(ctr), Some((_, replay))) = (ctr, guard.as_ref())
      && !replay.peek_fresh(ctr)
    {
      return Err(Error::Replay);
    }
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
    let (nonce_le, nonce) =
      self.verify_sid_and_dir(pkt, OBFS_AEAD_HDR_LEN, guard.as_ref().map(|(ec, _)| *ec))?;
    let ctr = guard.as_ref().map(|(..)| self.parse_nonce(nonce).1);
    if let (Some(ctr), Some((_, replay))) = (ctr, guard.as_ref())
      && !replay.peek_fresh(ctr)
    {
      return Err(Error::Replay);
    }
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
  pub(crate) fn open_aegis_in_place<'a, G: ReplayChecker>(
    &self,
    pkt: &'a mut [u8],
    guard: Option<(bool, &mut G)>,
  ) -> Result<&'a mut [u8]> {
    let (nonce_le, nonce) =
      self.verify_sid_and_dir(pkt, OBFS_AEAD_HDR_LEN, guard.as_ref().map(|(ec, _)| *ec))?;
    let ctr = guard.as_ref().map(|(..)| self.parse_nonce(nonce).1);
    if let (Some(ctr), Some((_, replay))) = (ctr, guard.as_ref())
      && !replay.peek_fresh(ctr)
    {
      return Err(Error::Replay);
    }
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
