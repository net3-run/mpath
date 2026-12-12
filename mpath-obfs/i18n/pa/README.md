# `ihash` ਉੱਤੇ ਆਧਾਰਿਤ ਡੇਟਾ-ਪੈਕਿਟ ਓਬਫਿਊਸ਼ਨ ਅਤੇ ਡੀਮਲਟੀਪਲੈਕਸਿੰਗ

`mpath-obfs` ਮਲਟੀਪਾਥ ਟ੍ਰਾਂਸਮਿਸ਼ਨ ਲਈ ਹਲਕਾ-ਫੁਲਕਾ ਸਟ੍ਰੀਮ ਓਬਫਿਊਸ਼ਨ, ਟੈਗ ਇੰਟੀਗ੍ਰਿਟੀ ਜਾਂਚ ਅਤੇ ਸਾਂਝੇ ਪੋਰਟ ਉੱਤੇ `O(1)` ਸੈਸ਼ਨ ਰਾਊਟਿੰਗ ਪ੍ਰਦਾਨ ਕਰਦਾ ਹੈ; [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) ਨਾਲ ਮਿਲ ਕੇ ਇਹ ਕਿਸੇ ਵੀ ਜ਼ੀਰੋ-ਕਾਪੀ ਏਸਿੰਕ੍ਰੋਨਸ ਲਿੰਕ ਨੂੰ ਸਿੱਧਾ ਵ੍ਰੈਪ ਕਰ ਸਕਦਾ ਹੈ।

ਪ੍ਰੋਟੋਕੋਲ ਦੋ ਠਿਕ ਪੈਕਿਟ-ਹੈੱਡਰ ਪ੍ਰਦਾਨ ਕਰਦਾ ਹੈ: `ihash` ਸਟ੍ਰੀਮ ਓਬਫਿਊਸ਼ਨ ਮੋਡ 20 ਬਾਈਟ ਦਾ ਹੁੰਦਾ ਹੈ (`wire_sid(8) | nonce(8) | tag(4)`), AEAD ਮੋਡ (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) 32 ਬਾਈਟ ਦਾ ਹੁੰਦਾ ਹੈ (ਨਾਲ 16 ਬਾਈਟ ਦਾ ਆਥੈਂਟੀਕੇਸ਼ਨ ਟੈਗ ਵੀ)। ਦੋਵੇਂ ਸਾਂਝੇ ਠਿਕ ਪੋਰਟਾਂ ਹੇਠਾਂ `O(1)` ਸੈਸ਼ਨ ਡੀਮਲਟੀਪਲੈਕਸਿੰਗ ਦਾ ਸਮਰਥਨ ਕਰਦੇ ਹਨ।

## ਪਰਫਾਰਮੈਂਸ ਤੁਲਨਾ

${ ./bench/overview.md }

## ਵਰਤੋਂ ਅਤੇ ਇੰਟਰਫੇਸ

```rust
//! `ObfsKey` ਨਾਲ ਇਨ-ਪਲੇਸ ਸੀਲਿੰਗ, `O(1)` ਸੈਸ਼ਨ ਪਛਾਣ ਅਤੇ ਇਨ-ਪਲੇਸ ਅਨਪੈਕਿੰਗ ਦਾ ਪ੍ਰਦਰਸ਼ਨ।

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // ਪਲੇਨਟੈਕਸਟ ਨੂੰ ਇਨ-ਪਲੇਸ ਓਬਫਿਊਸ਼ ਕਰੋ ਅਤੇ ਪਹਿਲੇ 20 ਬਾਈਟਾਂ ਵਿੱਚ ਓਬਫਿਊਸ਼ਨ ਹੈੱਡਰ ਅਤੇ ਚੈੱਕਸਮ ਟੈਗ ਲਿਖੋ
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // ਸਾਂਝੇ ਪੋਰਟ ਮਲਟੀਪਲੈਕਸਰ ਨੂੰ ਪੂਰਾ ਸੈਸ਼ਨ ਸਟੇਟ ਰੱਖਣ ਦੀ ਲੋੜ ਨਹੀਂ; ਇਹ `O(1)` ਵਿੱਚ ਸੈਸ਼ਨ ਪਛਾਣਕਾਰ ਨਿਕਾਲ ਸਕਦਾ ਹੈ
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // ਟੈਗ ਦੀ ਜਾਂਚ ਕਰੋ ਅਤੇ ਪਲੇਨਟੈਕਸਟ ਸਲਾਈਸ ਨੂੰ ਇਨ-ਪਲੇਸ ਮੁੜ ਬਹਾਲ ਕਰੋ
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

ਪੂਰਾ ਕੋਡ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs) ਵਿੱਚ ਵੇਖੋ।

### `ObfsKey` ਅਤੇ ਫ੍ਰੇਮ ਫਾਰਮੈਟ

- `ObfsKey::from_uuid(uuid)`: 16-ਬਾਈਟ ਸੈਸ਼ਨ UUID ਤੋਂ ਸੈਸ਼ਨ ਰਾਊਟਿੰਗ ID, ਟੈਗ ਸੀਡ ਅਤੇ ਰੈਂਡਮ-ਨੰਬਰ ਸਾਲਟ ਪੈਦਾ ਕਰਦਾ ਹੈ।
- `ObfsKey::peek_session_id(pkt)`: ਪੇਲੋਡ ਡੀਕ੍ਰਿਪਟ ਕੀਤੇ ਬਿਨਾਂ 20-ਬਾਈਟ ਪੈਕਿਟ-ਹੈੱਡਰ ਤੋਂ `session_id()` ਮੁੜ ਪ੍ਰਾਪਤ ਕਰਦਾ ਹੈ।
- `seal_in_place` / `seal_into`: `ihash` ਮੋਡ ਵਿੱਚ ਦਿਸ਼ਾ-ਵਿਭਾਜਕ nonce, XOR ਕੀ-ਸਟ੍ਰੀਮ ਅਤੇ 32-ਬਿੱਟ ਟੈਗ ਬਣਾਉਂਦਾ ਹੈ; `ObfsMode` ਵਿੱਚ AEAD ਚਾਲੂ ਹੋਣ ਉੱਤੇ `seal_aead_in_place`, `seal_aead256_in_place` ਅਤੇ `seal_aegis_in_place` ਵੀ ਉਪਲਬਧ ਹੁੰਦੇ ਹਨ।
- `open_in_place` / `open_shift`: ਸੈਸ਼ਨ ID ਅਤੇ 32-ਬਿੱਟ ਟੈਗ ਦੀ ਜਾਂਚ ਕਰਕੇ ਇਨ-ਪਲੇਸ ਡੀਓਬਫਿਊਸ਼ ਕਰਦਾ ਹੈ।
- `open_in_place_table`: ਉੱਪਰ ਦੱਸੀਆਂ ਜਾਂਚਾਂ ਉੱਤੇ ਦਿਸ਼ਾ-ਬਿੱਟ ਅਤੇ ਬਹੁ-ਸੰਦੇਸ਼ਕ ਰੀਪਲੇਅ ਟੇਬਲ ਜੋੜਦਾ ਹੈ; ਸਰਵਰ ਲਈ ਇੱਕੋ ਸੈਸ਼ਨ ਦੇ ਰੋਮਿੰਗ ਪਾਥਾਂ ਨੂੰ ਇੱਕੋ ਟੇਬਲ ਉੱਤੇ ਮੁੜ ਵਰਤਣ ਲਈ ਢੁਕਵਾਂ ਹੈ।

### `ObfsLink` ਲਿੰਕ ਵ੍ਰੈਪਰ

[mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) ਦਾ `AsyncLink<B>` ਫੀਚਰ ਲਾਗੂ ਕਰਦਾ ਹੈ:

- ਭੇਜਣ-ਪ੍ਰਾਪਤ ਕਰਨ ਦੀ ਪ੍ਰਕਿਰਿਆ ਕਾਲਰ ਵੱਲੋਂ ਮੋੜੇ `OwnedBuf` ਦੇ ਅੰਦਰ ਹੀ ਇਨ-ਪਲੇਸ ਪ੍ਰੋਸੈਸਿੰਗ ਅਤੇ ਜਾਂਚ ਪੂਰੀ ਕਰਦੀ ਹੈ, ਵਾਧੂ ਹੀਪ ਬਫ਼ਰ ਅਲਾਕੇ ਨਹੀਂ ਕਰਦੀ।
- `recv_meta_bytes` ਸਿੱਧਾ `BytesMut` ਉੱਤੇ ਇਨ-ਪਲੇਸ ਅਨਪੈਕਿੰਗ ਕਰਦਾ ਹੈ; GRO ਸੈਗਮੈਂਟ ਇੱਕੋ ਰਿਸੀਵ ਮੈਮੋਰੀ ਸਾਂਝੀ ਕਰਦੇ ਹਨ। `try_recv_mmsg` ਇਨ-ਪਲੇਸ ਜਾਂਚ ਤੋਂ ਬਾਅਦ `RxMeta::head` ਅਤੇ `buf_idx` ਰਾਹੀਂ ਜ਼ੀਰੋ-ਕਾਪੀ ਡਿਲਿਵਰੀ ਕਰਦਾ ਹੈ।
- `new_aead`, `new_aead256`, `new_aead256_shared` ਅਤੇ `new_aegis` ਰਾਹੀਂ AES-128-GCM, ਸਾਂਝੇ ਰੋਟੇਟਿੰਗ ਕੀ ਵਾਲਾ ਦਿਸ਼ਾਤਮਕ AES-256-GCM ਜਾਂ AEGIS-128L ਚਾਲੂ ਕੀਤੇ ਜਾਂਦੇ ਹਨ; ਅਨੁਰੂਪ ਰੂਪ ਵਿੱਚ `open_aead_in_place`, `open_aead256_in_place` ਅਤੇ `open_aegis_in_place` ਵੀ ਉਪਲਬਧ ਹਨ।
- ਸਾਰੇ ਕੰਸਟ੍ਰਕਟਰ ਡਿਫਾਲਟ ਤੌਰ 'ਤੇ ਦਿਸ਼ਾ-ਜਾਂਚ ਅਤੇ 2048-ਬਿੱਟ ਸਲਾਈਡਿੰਗ ਰੀਪਲੇਅ ਵਿੰਡੋ ਚਾਲੂ ਕਰਦੇ ਹਨ; ਰੀਪਲੇਅ ਟੇਬਲ 8 sender ਤੋਂ ਸ਼ੁਰੂ ਹੋ ਕੇ ਲੋੜ ਅਨੁਸਾਰ ਵਧਦੀ ਹੈ, ਜੋ ਸਰਵਰ ਦੇ ਮਲਟੀਪਾਥ ਅਤੇ ਪੋਰਟ-ਹੋਲ ਪੰਚਿੰਗ ਪ੍ਰੋਬ ਫੈਨ-ਆਉਟ ਨੂੰ ਕਵਰ ਕਰਦੀ ਹੈ। ਸਿਰਫ਼ ਉੱਪਰਲੇ ਪੱਧਰ 'ਤੇ ਸਮਾਨ ਜਾਂਚ ਪਹਿਲਾਂ ਹੀ ਕੀਤੀ ਹੋਵੇ ਤੇ ਹੀ `without_replay_guard` ਨਾਲ ਬੰਦ ਕਰੋ।
- ਸਾਰੇ ਕੰਸਟ੍ਰਕਟਰ `getrandom` ਰਾਹੀਂ ਹਰ ਲਿੰਕ ਲਈ ਆਲਸ਼ੁਦਾ 23-ਬਿੱਟ ਸੰਦੇਸ਼ਕ ID ਵੰਡਦੇ ਹਨ, ਤਾਂ ਜੋ ਇੱਕੋ ਸੈਸ਼ਨ ਦੇ ਬੜਾਦ ਪਾਥ nonce ਦੁਬਾਰਾ ਵਰਤ ਨਾ ਕਰਨ; `with_tx_ctr` ਸਿਰਫ਼ ਹੇਠਲੇ 40 ਬਿੱਟਾਂ ਦਾ ਪੈਕਿਟ ਕ੍ਰਮ-ਨੰਬਰ ਓਵਰਰਾਈਟ ਕਰਦਾ ਹੈ, ਖਤਮ ਹੋਣ ਉੱਤੇ `mpath_link::Error::NonceExhausted` ਮੋੜਦਾ ਹੈ।
- ਅਧਿਸਥਲ ਲਿੰਕ ਦੇ `send_many` ਅਤੇ Linux GSO ਬੈਚ-ਸੈਂਡ ਯੋਗਤਾ ਨੂੰ ਪਾਰ-ਦਰਸ਼ੀ ਢੰਗ ਨਾਲ ਅੱਗੇ ਪਹੁੰਚਾਉਂਦਾ ਹੈ।

## ਪਰਫਾਰਮੈਂਸ ਮੁਲਾਂਕਣ ਦੇ ਵੇਰਵੇ

${ ./bench/detail.md }
