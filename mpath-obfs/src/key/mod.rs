mod cipher;
mod replay;

pub use cipher::ObfsKey;
pub(crate) use replay::ReplayChecker;
pub use replay::{REPLAY_WIN_BITS, ReplayTable, ReplayWindow};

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
/// AEGIS-128L authentication tag width used on the wire.
const AEGIS_TAG_BYTES: usize = 16;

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
