# Mì-chlaonadh phacaidhean agus dì-mhallachadh stèidhichte air `ihash`

`mpath-obfs` a’ toirt mì-chlaonadh srutha aotrom, dearbhadh slànachd leubail agus ruathar choinneamhan `O(1)` thar phort cho-roinnte do ghiùlan ioma-shligheach; còmhla ri [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) faodar ceangal asioncronach sam bith gun chopaigeadh a chòmhdachadh gu dìreach.

Tha an t-protacal a’ toirt seachad dà cheann-pacaid seasmhach: tha modh mì-chlaonadh srutha `ihash` 20 bait (`wire_sid(8) | nonce(8) | tag(4)`), agus tha modh AEAD (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) 32 bait (a’ giùlachd leubail dhearbaidh 16-bait a bharrachd); tha an dà chuid a’ toirt taic do dhì-mhallachadh choinneamhan `O(1)` fo phort sheasmhach cho-roinnte.

## Coimeas coileanaidh

${ ./bench/overview.md }

## Cleachdadh agus eadar-aghaidh

```rust
//! Eiseimplidh phacaidh in-situ le `ObfsKey`, aithneachadh choinneimh `O(1)` agus dì-phacaidh in-situ.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Mì-chlaonadh an teacsa shoilleir in-situ agus sgrìobhadh a’ cheann-mhì-chlaonaidh is a’ leubail dhearbhadh dhan chiad 20 bait
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Chan fheum am fear-mullachadh port cho-roinnte staid iomlan a’ choinneimh a chumail gus ID a’ choinneimh a tharraing a-mach ann an O(1)
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Dearbhaich an leubail dhearbhadh agus ath-stèidhich an t-sliotan teacsa shoilleir in-situ
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Faic [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs) airson a’ chòd iomlan.

### `ObfsKey` agus cruth nan

- `ObfsKey::from_uuid(uuid)` a' leasachadh ID rianachd seisein, sìol leubail is salann air thuaiream bho UUID seisein 16 byte.
- `ObfsKey::peek_session_id(pkt)` gun an t-acrachas a dhì-chòdachadh, ath-tharraing `session_id()` bho cheann-pacaid 20 byte.
- `seal_in_place` / `seal_into`: ann am modh `ihash`, a' gineadh nonce a tha a' deasbad an t-slighe, sruth iuchair XOR is leubail 32-bit; nuair a chuireas `ObfsMode` AEAD an gnìomh, thèid `seal_aead_in_place`, `seal_aead256_in_place` is `seal_aegis_in_place` a thoirt seachad cuideachd.
- `open_in_place` / `open_shift`: a' dearbhadh ID seisein is leubail 32-bit, is a' cur às dha a' phògachadh san àite fhèin.
- `open_in_place_table`: a bharrachd air an dearbhadh gu h-àrd, a' cur a-steach bit slighe is clàr ath-chluiche ioma-luchd-sgaoilidh; freagarrach airson an t-seirbheis aon chlàr a chleachdadh a-rithist airson slighean gluais an aon sheisein.

### `ObfsLink` cuairtiche-lìn

A' cur an gnìomh feart `AsyncLink<B>` bho [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- Tha an t-ath-ghluasad a' crìochbachd san `OwnedBuf` a thilleas an neach-gairm, le pròiseas is dearbhadh san àite fhèin, gun sònrachadh bhufair a bharrachd air a' chruach.
- Tha `recv_meta_bytes` a' dì-phacadh gu dìreach air `BytesMut` san àite fhèin; roinneann pàirtean GRO an aon bhloca cuimhne ghlacadh; thèid `try_recv_mmsg` a dhearbhadh san àite fhèin an uairsin air a lìbhrigeadh gun ghluasad tro `RxMeta::head` is `buf_idx`.
- Tro `new_aead`, `new_aead256`, `new_aead256_shared` is `new_aegis`, ghabhail ri AES-128-GCM, AES-256-GCM le iuchair cearcall roinnte a rèir slighe, no AEGIS-128L; a' toirt seachad `open_aead_in_place`, `open_aead256_in_place` is `open_aegis_in_place` a rèir sin.
- Tha gach togairleach a' cur an gnìomh dearbhadh slighe is uinneag ath-chluiche sleamhnachaidh 2048-bit mar bhun-roghainn; fàsaidh an clàr ath-chluiche a rèir feum bho 8 luchd-sgaoilidh, a' còmhdach ioma-shlighe an t-seirbhis is sgaoileadh sgrùdaidh puinnseag. Cleachd `without_replay_guard` dìreach nuair a tha an t-ùrlar gu h-àrd air dearbhadh co-ionann a dhèanamh mar-thà.
- Bidh gach togairleach a' cleachdadh `getrandom` gus ID luchd-sgaoilidh 23-bit fa leth a chur ri gach lìn, gus nach roinn slighean co-bhràthair an aon sheisein an aon nonce; chan eil `with_tx_ctr` ach a' sgrìobhadh thairis air 40 bit ìosal àireamh phacaid, is a' tilleadh `mpath_link::Error::NonceExhausted` nuair a thèid iad às.
- A' leantainn air adhart `send_many` is comas sgaoilidh-bhuidhinn Linux GSO bho'n lìn bhunasach.

## Mion-fhiosrachadh measaidh coileanaidh

${ ./bench/detail.md }
