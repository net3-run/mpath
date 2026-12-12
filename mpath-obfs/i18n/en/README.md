# Packet Obfuscation and Demultiplexing Based on `ihash`

`mpath-obfs` provides lightweight stream obfuscation, tag integrity verification, and shared-port `O(1)` session routing for multipath transport, and can wrap any zero-copy async link out of the box when paired with [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link).

The protocol offers two fixed header formats: the `ihash` stream-obfuscation mode is 20 bytes (`wire_sid(8) | nonce(8) | tag(4)`), and the AEAD modes (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) are 32 bytes (carrying an additional 16-byte authentication tag). Both support `O(1)` session demultiplexing over a shared fixed port.

## Performance Comparison

${ ./bench/overview.md }

## Usage and Interface

```rust
//! Demonstrates `ObfsKey` in-place sealing, `O(1)` session identification, and in-place unsealing.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // In-place obfuscation of plaintext, writing the obfuscation header and checksum tag into the first 20 bytes
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // The shared-port demultiplexer extracts the session identifier in O(1) without holding full session state
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Verifies the tag and restores the plaintext slice in place
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

See [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs) for the full code.

### `ObfsKey` and Frame Format

- `ObfsKey::from_uuid(uuid)`: derives the session routing ID, tag seed, and nonce salt from a 16-byte session UUID.
- `ObfsKey::peek_session_id(pkt)`: recovers `session_id()` from the 20-byte header without decrypting the payload.
- `seal_in_place` / `seal_into`: in `ihash` mode, generates a direction-distinguishing nonce, XOR keystream, and 32-bit tag; when `ObfsMode` enables AEAD, additional `seal_aead_in_place`, `seal_aead256_in_place`, and `seal_aegis_in_place` are provided.
- `open_in_place` / `open_shift`: validates the session ID and 32-bit tag, then deobfuscates in place.
- `open_in_place_table`: adds direction-bit checking and a multi-sender replay table on top of the above validations, suitable for server-side roaming paths that share a single table per session.

### `ObfsLink` Link Wrapper

Implements the `AsyncLink<B>` trait of [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- Send and receive operations perform in-place processing and validation within the caller-reclaimed `OwnedBuf`, with no extra heap-buffer allocation.
- `recv_meta_bytes` unpacks directly in place on `BytesMut`; GRO segments share the same receive buffer. `try_recv_mmsg` validates in place, then delivers zero-copy via `RxMeta::head` and `buf_idx`.
- `new_aead`, `new_aead256`, `new_aead256_shared`, and `new_aegis` enable AES-128-GCM, direction-aware AES-256-GCM with a shared round key, or AEGIS-128L respectively, with corresponding `open_aead_in_place`, `open_aead256_in_place`, and `open_aegis_in_place`.
- All constructors enable direction validation and a 2048-bit sliding replay window by default; the replay table grows on demand starting from 8 senders, covering server-side multipath and hole-punching probe fan-out. Disable it via `without_replay_guard` only when an equivalent check is already performed at a higher layer.
- All constructors assign each link an independent 23-bit sender ID via `getrandom`, ensuring sibling paths of the same session never reuse a nonce; `with_tx_ctr` overwrites only the low 40-bit packet counter and returns `mpath_link::Error::NonceExhausted` when exhausted.
- Passes through the underlying link's `send_many` and Linux GSO batch-send capabilities.

## Performance Evaluation Details

${ ./bench/detail.md }
