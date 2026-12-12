# Míshcagáil agus dé-íospartú pacáistí bunaithe ar `ihash`

Tugann `mpath-obfs` míshcagáil éadrom sreafaí, seiceáil sláine lipéid agus rútháil seisiúin `O(1)` ar phort comhroinnte do tharchur ilbhealaí; in éineacht le [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link), is féidir é a chur go díreach timpeall ar aon nasc asionasach gan chóipeáil.

Tugann an prótacal dhá chineál ceannphacáiste seasta: tá an mód míshcagáin sreafaí `ihash` 20 bait (`wire_sid(8) | nonce(8) | tag(4)`), agus tá an mód AEAD (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) 32 bait (agus lipéad fíoraithe breise 16 bait ann); tacaíonn an dá cheann le dí-íospartú seisiún `O(1)` faoi phort seasta comhroinnte.

## Comparáid fheidhmíochta

${ ./bench/overview.md }

## Úsáid agus comhéadan

```rust
//! Léiríonn sé pacáistiú in-situ `ObfsKey`, aithint seisiún `O(1)` agus díphacáistiú in-situ.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Dún in-situ an téacs soiléir agus scríobh ceannphacáiste míshcagáin agus lipéad seicéil isteach sna 20 chéad bhait
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Ní gá don ré-úsáideoir port comhroinnte staid iomlán an seisiúin a choinneáil chun aitheantas an seisiú
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Seiceáil na leideanna agus na sleamhnáin téacs shoiléire a aisghabháil in áit
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Féach [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs) chun an cód iomlán a fheiceáil.

### `ObfsKey` agus formáid na n-frámaí

- `ObfsKey::from_uuid(uuid)`: ID ruithe an tseiseáin, síol an leide agus salann randamach a dhíorthú ó UUID seiseáin 16 bhít.
- Aigíonn `ObfsKey::peek_session_id(pkt)` an `session_id()` ó cheannphacáiste 20 byte gan an t-iolraí a dhíchriptiú.
- I n-modh `ihash`, ghinnteer `seal_in_place` / `seal_into` nonce atreoiúil, sruth eochrach XOR agus comhartha 32 bit; nuair a chuireann `ObfsMode` AEAD ar feidhm, soláthraítear `seal_aead_in_place`, `seal_aead256_in_place` agus `seal_aegis_in_place` freisin.
- Seiceálann `open_in_place` / `open_shift` ID an tseisiúin agus an comhartha 32 bit, ansin díshéimheann ar an áit.
- Cuirtear `open_in_place_table` bit atreoiúil agus tábla athsheolta ilsheoladóra leis na seiceálacha thuas; oiriúnach do na hairí an tábla amháin a athúsáid thar slíonna ramallacha den tseisiún céanna.

### `ObfsLink` cláireadh naisc

Sainíonn sé an tréith `AsyncLink<B>` ó [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- Críohtaithear an chur faoi láimh ar an áit agus an seiceáil laistigh den `OwnedBuf` a thugann an glaoichear ar ais, gan aon scraggadh gutháin bhreise a dháileáil.
- Deimpíonn `recv_meta_bytes` ar `BytesMut` ar an áit, agus roinnn roinnneacha GRO an cuimhne glactha chéanna; seiceálann `try_recv_mmsg` ar an áit ansin, agus seachadaíonn trína `RxMeta::head` agus `buf_idx` gan aon aistrim.
- Is féidir AES-128-GCM, AES-256-GCM atreoiúil le heochra cóimheaithe, nó AEGIS-128L a chur ar feidhm trí `new_aead`, `new_aead256`, `new_aead256_shared` agus `new_aegis`, agus soláthraítear `open_aead_in_place`, `open_aead256_in_place` agus `open_aegis_in_place` go comhfhreastalaigh.
- Cuirtear seiceáil atreoiúil agus fuinneog athsheolta shleamhnaithe 2048 bit ar feidhm de réir réamhshocruithe sa chumraíocht gach; méadaíonn an tábla athseolta ó 8 sheoladóir de réir fiartha, ag cuimhneachadh iompar ilbhealaíochta agus scártaireacha túisc na hairí. Ní úsáidtear `without_replay_guard` ach amháin nuair a rinneadh seiceáil chomhionann san uachtar.
- Dáileoidh gach cumraíocht ID seoladóra 23 bit neamhspleách do gach nasc trí `getrandom`, iona nach n-athúsáidfál slíonna dearthacha den tseisiún céanna nonce; scribes `with_tx_ctr` na 40 bit íochtaracha den uimhir shreabha pacáiste amháin, agus iníonn sé `mpath_link::Error::NonceExhausted` nuair a bhfuil é ag eascair.
- Treoseann sé `send_many` an naisc íochtarach agus cumas curtha faoi láimh bailithe Linux GSO.

## Mionsonraíon meacanaíochta feabhasa

${ ./bench/detail.md }
