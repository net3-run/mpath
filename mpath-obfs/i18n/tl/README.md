# Pag-obfuscate at pag-demultiplex ng mga data packet gamit ang `ihash`

Nagbibigay ang `mpath-obfs` ng magaan na stream obfuscation, tag integrity check, at `O(1)` session routing sa shared port para sa multi-path transmission. Kapag isinama sa [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link), maaari nitong direktang i-wrap ang anumang zero-copy asynchronous link.

Nag-aalok ang protocol ng dalawang uri ng fixed header: 20 bytes para sa `ihash` stream obfuscation mode (`wire_sid(8) | nonce(8) | tag(4)`), at 32 bytes para sa AEAD mode (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) na may karagdagang 16-byte authentication tag. Parehong sinusuportahan ang `O(1)` session demultiplexing sa ilalim ng shared fixed port.

## Paghahambing ng performance

${ ./bench/overview.md }

## Paggamit at interface

```rust
//! Ipinapakita ang in-place packet sealing ng `ObfsKey`, `O(1)` session identification, at in-place packet unsealing.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // I-obfuscate ang plaintext nang in-place at isulat ang obfuscation header at verification tag sa unang 20 bytes
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Ang shared port multiplexer ay kayang kunin ang session identifier nang O(1) nang hindi kailangang panatilihin ang buong session state
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // I-verify ang tag at i-restore ang plaintext slice nang in-place
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Ang kumpletong code ay matatagpuan sa [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` at frame format

- `ObfsKey::from_uuid(uuid)`: Nagde-derive ng session routing ID, tag seed, at random salt mula sa 16-byte session UUID.
- `ObfsKey::peek_session_id(pkt)`: Kinukuha ang `session_id()` mula sa 20-byte header nang hindi na-de-decrypt ang payload.
- `seal_in_place` / `seal_into`: Sa `ihash` mode, bumubuo ng direction-distinguished nonce, XOR key stream, at 32-bit tag; kapag naka-enable ang AEAD sa `ObfsMode`, nagbibigay din ng `seal_aead_in_place`, `seal_aead256_in_place`, at `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: I-verify ang session ID at 32-bit tag, at i-deobfuscate nang in-place.
- `open_in_place_table`: Bukod sa nabanggit na verification, idinaragdag nito ang direction bit at multi-sender replay table, na angkop para sa server na gumagamit ng iisang table para sa roaming path reuse ng parehong session.

### `ObfsLink` link wrapper

Ipinapatupad ang `AsyncLink<B>` trait ng [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- Ang pag-send at pag-receive ay isinasagawa nang in-place sa loob ng `OwnedBuf` na ibinigay ng caller, nang walang karagdagang heap buffer allocation.
- Ang `recv_meta_bytes` ay direktang nagde-decode nang in-place sa `BytesMut`, at ang mga GRO segment ay nagbabahagi ng iisang receive memory; ang `try_recv_mmsg` ay nagbe-verify nang in-place at naghahatid gamit ang `RxMeta::head` at `buf_idx` nang walang data movement.
- Sa pamamagitan ng `new_aead`, `new_aead256`, `new_aead256_shared`, at `new_aegis`, maaaring i-enable ang AES-128-GCM, direction-aware AES-256-GCM na may shared round keys, o AEGIS-128L, at magbibigay ng katumbas na `open_aead_in_place`, `open_aead256_in_place`, at `open_aegis_in_place`.
- Ang lahat ng constructor ay default na naka-enable ang direction check at 2048-bit sliding replay window; ang replay table ay lumalaki ayon sa pangangailangan simula sa 8 sender, na sumasaklaw sa multi-path at hole-punching fanout ng server. Gamitin lamang ang `without_replay_guard` para i-disable ito kung mayroon nang katumbas na verification sa upper layer.
- Ang lahat ng constructor ay gumagamit ng `getrandom` para magtalaga ng hiwalay na 23-bit sender ID sa bawat link, upang hindi mag-reuse ng nonce ang mga sibling path ng parehong session; ang `with_tx_ctr` ay nag-o-overwrite lamang sa mababang 40 bits ng packet sequence number, at kapag naubos na, magbabalik ng `mpath_link::Error::NonceExhausted`.
- Nagpapasa ng `send_many` at Linux GSO batch send capabilities ng underlying link.

## Detalye ng performance evaluation

${ ./bench/detail.md }
