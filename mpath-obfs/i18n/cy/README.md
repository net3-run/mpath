# Cuddio a dadelfennu pecynnau ar sail `ihash`

Mae `mpath-obfs` yn darparu cuddio llif ysgafn, gwirio cyfanrwydd labeli a llywio sesiynau `O(1)` ar borth cydweithredol ar gyfer trosglwyddiad aml-lwybr; gyda [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link), gellir amgáu unrhyw gyswllt asincronol heb gopïo.

Mae'r protocol yn cynnig dwy benawd sefydlog: mae modd cuddio llif `ihash` yn 20 bait (`wire_sid(8) | nonce(8) | tag(4)`), tra bod modd AEAD (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) yn 32 bait (gyda label dilysu ychwanegol o 16 bait). Mae'r ddau yn cefnogi dadelfennu sesiynau `O(1)` ar borth cydweithredol sefydlog.

## Cymhariaeth perfformiad

${ ./bench/overview.md }

## Defnydd a rhyngwynebau

```rust
//! Dangosydd `ObfsKey` pecynnu ar y lle, adnabod sesiynau `O(1)` a datglicio ar y lle.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Cuddio testun clir ar y lle ac ysgrifennu penawd cuddio a label gwirio yn y 20 bait cyntaf
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Gall ailddefnyddiwr porth cydweithredol dynnu manylion sesiwn mewn O(1) heb gadw cyflwr sesiwn cyflawn
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Gwirio'r label ac adfer y darn testun clir ar y lle
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Gweler y cod cyflawn yn [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` a fformat ffrâm

- `ObfsKey::from_uuid(uuid)`: Deillio ID llywio sesiwn, had label a halen rhif ar hap o UUID sesiwn 16 bait.
- `ObfsKey::peek_session_id(pkt)`: Adfer `session_id()` o benawd 20 bait heb ddatgryptio'r llwyth.
- `seal_in_place` / `seal_into`: Yn y modd `ihash`, cynhyrchu nonce â gwahaniaeth cyfeiriad, llif allwedd XOR a label 32-bit; pan fo `ObfsMode` yn actifadu AEAD, darparu hefyd `seal_aead_in_place`, `seal_aead256_in_place` a `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: Gwiriwch ID sesiwn a label 32-bit, a datguddio ar y lle.
- `open_in_place_table`: Ychwanegir bit cyfeiriad a thabl ail-lwytho aml-sender at y gwiriadau uchod; addas i weinydd ailddefnyddio un tabl ar gyfer llwybrau symudol yr un sesiwn.

### Amgáu cyswllt `ObfsLink`

Gweithredu nodwedd `AsyncLink<B>` o [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- Digwydd y broses o dderbyn, anfon a gwirio ar y lle o fewn `OwnedBuf` a ddychwelir gan y galwr, heb neilltuo byfferi stac ychwanegol.
- Mae `recv_meta_bytes` yn datglicio ar y lle yn uniongyrchol ar `BytesMut`, gan rannu'r un cof derbyn rhwng segmentau GRO; mae `try_recv_mmsg` yn gwirio ar y lle ac yn cyflwyno heb symud data drwy `RxMeta::head` a `buf_idx`.
- Drwy `new_aead`, `new_aead256`, `new_aead256_shared` a `new_aegis`, gellir actifadu AES-128-GCM, AES-256-GCM cyfeiriadol â allwedd cylchredol gydweithredol, neu AEGIS-128L, a darparu `open_aead_in_place`, `open_aead256_in_place` a `open_aegis_in_place` yn ôl eu trefn.
- Mae pob adeiladwr yn actifadu gwirio cyfeiriad a ffenestr ail-lwytho llithro 2048-bit yn ddiofyn; mae'r tabl ail-lwytho'n tyfu wrth angen ar ôl 8 sender, gan gorchuddio aml-lwybrau gweinydd a gollyngiad canfod drilio. Dim ond pan fydd y haen uchod eisoes wedi gwneud gwiriadau tebyg y dylid defnyddio `without_replay_guard` i'w gau.
- Mae pob adeiladwr yn defnyddio `getrandom` i neilltuo ID sender 23-bit unigryw i bob cyswllt, fel nad yw llwybrau brawd yr un sesiwn yn ail-ddefnyddio nonce; mae `with_tx_ctr` yn drosysgrifennu dim ond 40-bit isaf y rhif pecyn, ac pan fydd yn rhedeg allan mae'n dychwelyd `mpath_link::Error::NonceExhausted`.
- Trawsbasio capasiti `send_many` a anfon bach Linux GSO o'r cyswllt isaf.

## Manylion gwerthusiad perfformiad

${ ./bench/detail.md }
