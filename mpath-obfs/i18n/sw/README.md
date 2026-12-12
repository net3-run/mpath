# Uviringishaji na Kugawanya Tena kwa Pakiti kwa Kutegemea `ihash`

`mpath-obfs` hutoa uviringishaji mwepesi wa mtiririko, uthibitishaji wa ukamilifu wa lebo, na urejeshaji wa mazungumzo wa `O(1)` kwenye bandia inayoshirikiwa kwa ajili ya usafirishaji wa njia nyingi; pamoja na [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) inaweza kufungashia moja kwa moja kitu chochote cha kiungo cha asinkroni kisichohitaji nakala ya data.

Protokoli hutoa aina mbili za vichwa vya pakiti vilivyowekwa: hali ya uviringishaji wa mtiririko ya `ihash` ni baiti 20 (`wire_sid(8) | nonce(8) | tag(4)`), huku hali ya AEAD (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) ikiwa baiti 32 (ikiwa na lebo ya uthibitishaji ya baiti 16); zote zinasaidia kugawanya tena mazungumzo ya `O(1)` chini ya bandia iliyowekwa inayoshirikiwa.

## Ulinganishaji wa Utendaji

${ ./bench/overview.md }

## Matumizi na Vizio

```rust
//! Onyesho la kufungashia pakiti mahali pake kwa `ObfsKey`, kutambua mazungumzo ya `O(1)`, na kufungua pakiti mahali pake.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Viringisha maandishi ya kawaida mahali pake na uweke kichwa cha uviringishaji pamoja na lebo ya uthibitishaji katika baiti 20 za kwanza
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Kigawanya bandia inayoshirikiwa kinaweza kutoa utambulisho wa mazungumzo kwa `O(1)` bila kuhifadhi hali kamili ya mazungumzo
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Thibitisha lebo na urejeshe kipande cha maandishi ya kawaida mahali pake
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Msimbo kamili unapatikana katika [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` na Muundo wa Fremu

- `ObfsKey::from_uuid(uuid)`: Hutolea utambulisho wa urejeshaji wa mazungumzo, mbegu ya lebo, na chumvi ya nambari nasibu kutoka kwa UUID ya mazungumzo ya baiti 16.
- `ObfsKey::peek_session_id(pkt)`: Hurudisha `session_id()` kutoka kwenye kichwa cha pakiti cha baiti 20 bila kufumbua mzigo.
- `seal_in_place` / `seal_into`: Katika hali ya `ihash`, huzalisha nonce inayotofautisha mwelekeo, mtiririko wa ufunguo wa XOR, na lebo ya biti 32; wakati `ObfsMode` inawasha AEAD, pia hutoa `seal_aead_in_place`, `seal_aead256_in_place`, na `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: Huthibitisha utambulisho wa mazungumzo na lebo ya biti 32, kisha huondoa uviringishaji mahali pake.
- `open_in_place_table`: Huongeza biti ya mwelekeo na jedwali la kuzuia utumaji upya kutoka watumaji wengi juu ya uthibitishaji ulio hapo juu; inafaa kwa seva inayotumia jedwali moja kwa njia mbalimbali za uhamaji za mazungumzo yale yale.

### Kifungashio cha Kiungo cha `ObfsLink`

Hutekeleza sifa ya `AsyncLink<B>` ya [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- Matendo ya kutuma na kupokea yanakamilika na kuthibitishwa mahali pake ndani ya `OwnedBuf` inayorudishwa na mteja, bila kutenga kumbukumbu ya ziada kwenye heap.
- `recv_meta_bytes` hufungua pakiti mahali pake moja kwa moja kwenye `BytesMut`, huku vipande vya GRO vikiushiriki nafasi ileile ya kumbukumbu ya kupokea; `try_recv_mmsg` huthibitisha mahali pake kisha huihakikisha data bila kuhamisha kwa kutumia `RxMeta::head` na `buf_idx`.
- Kwa kutumia `new_aead`, `new_aead256`, `new_aead256_shared`, na `new_aegis`, unaweza kuwezesha AES-128-GCM, AES-256-GCM yenye mwelekeo na ufunguo unaoshirikiwa, au AEGIS-128L, na kwa hiyo hutolewa pia `open_aead_in_place`, `open_aead256_in_place`, na `open_aegis_in_place`.
- Vjenzi vyote huanza kwa kuwezesha uthibitishaji wa mwelekeo na dirisha la usogezaji la kuzuia utumaji upya la biti 2048; jedwali la kuzuia utumaji upya huanza na watumaji 8 na hukua kadiri inavyohitajika, kufunika njia nyingi za seva na kugawanya uchunguzi wa kupenya. Tumia `without_replay_guard` kuzima tu ikiwa tabaka la juu tayari limefanya uthibitishaji huo huo.
- Vjenzi vyote hutumia `getrandom` kutenga utambulisho tofauti wa mtumaji wa biti 23 kwa kila kiungo, ili njia ndugu za mazungumzo yale yale zisiretue nonce; `with_tx_ctr` huandika upya tu biti 40 za chini za nambari ya pakiti, na inapokwisha hurejesha `mpath_link::Error::NonceExhausted`.
- Hupitisha uwezo wa `send_many` wa kiungo cha chini pamoja na uwezo wa kutuma vikundi wa Linux GSO.

## Maelezo ya Tathmini ya Utendaji

${ ./bench/detail.md }
