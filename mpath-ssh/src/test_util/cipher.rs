use hio::buf::AsyncReadRent;

use crate::{CipherKind, cipher::CipherState, kex::derive_key_bytes};

/// Mock SSH AEAD packet cipher used by the test server harness.
pub struct MockCipher {
  inner: CipherState,
}

impl MockCipher {
  #[must_use]
  pub const fn none() -> Self {
    Self {
      inner: CipherState::none(),
    }
  }

  #[must_use]
  pub fn from_kex(kind: CipherKind, key: Vec<u8>, iv: [u8; 12]) -> Self {
    let inner = CipherState::from_kex(kind, &iv, &key).unwrap_or_else(|_| CipherState::none());
    Self { inner }
  }

  /// Encrypts one SSH payload into a full wire frame under `seq`.
  #[must_use]
  pub fn seal(&mut self, seq: u32, payload: &[u8]) -> Vec<u8> {
    self.inner.seal_packet(seq, payload).unwrap_or_default()
  }

  /// Reads and decrypts one SSH payload; `None` means the peer closed the stream.
  pub async fn read_pkt<R: AsyncReadRent>(
    &mut self,
    rd: &mut R,
    stash: &mut Vec<u8>,
    seq: u32,
  ) -> Option<Vec<u8>> {
    while stash.len() < 4 {
      let (res, buf) = rd.read(Vec::with_capacity(4096)).await;
      let n = res.ok()?;
      if n == 0 {
        return None;
      }
      stash.extend_from_slice(&buf[..n]);
    }
    let len_arr: [u8; 4] = stash[..4].try_into().ok()?;
    let body_len = self.inner.peek_packet_len(seq, len_arr).ok()?;
    let total = 4 + body_len + self.inner.kind().tag_len();
    while stash.len() < total {
      let (res, buf) = rd.read(Vec::with_capacity(4096)).await;
      let n = res.ok()?;
      if n == 0 {
        return None;
      }
      stash.extend_from_slice(&buf[..n]);
    }
    let mut frame: Vec<u8> = stash.drain(..total).collect();
    self.inner.open_packet(seq, &mut frame).ok()
  }
}

/// Derives one RFC 4253 key/IV block with SHA-256 extension for `len` bytes.
#[must_use]
pub fn derive_kex_bytes(
  k_mpint: &[u8],
  exchange_hash: &[u8; 32],
  letter: u8,
  session_id: &[u8],
  len: usize,
) -> Vec<u8> {
  derive_key_bytes(k_mpint, exchange_hash, letter, session_id, len)
}
