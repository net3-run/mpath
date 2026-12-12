# Pakkaofblanding og endurbeitingu byggð á `ihash`

`mpath-obfs` veitir léttvæga streymisofblandingu, heildarvottun merkja og `O(1)` samtalaleiðingu með sameiginlegum höfum fyrir fjölleiðarflutning. Í samspili við [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) má beinlínis pakka hvaða ósamhliða tengi án afritunar sem er.

Protókollin býður upp á tvo fasta pakkaaufhöfði: `ihash`-ofblandingarstíllinn er 20 baita (`wire_sid(8) | nonce(8) | tag(4)`), en AEAD-stíllinn (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) er 32 baita (og ber aukalega 16 bita staðfestingarmerk). Báðir styðja `O(1)` endurbeitingu samtala með sameiginlegum föstum höfum.

## Afkastasamanburður

${ ./bench/overview.md }

## Notkun og viðmót

```rust
//! Sýnir staðbundna pakkaingu með `ObfsKey`, `O(1)` samtalsauðkenningu og staðbundna afpökkun.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Ofblandar greiðtexta á staðnum og skrifar ofblandingarhaus og vottunarmerk í fyrstu 20 baitana
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Endurbeitingarrit fyrir sameiginlega höf þarf ekki að halda á heildarástandi samtalsins til að sækja samtalsauðkenni á O(1) tíma
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Vottar merkið og endurskapar greiðtextabita á staðnum
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Heildarkóðinn er í [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` og rammaform

- `ObfsKey::from_uuid(uuid)`: leiðir út samtalsleiðsluauðkenni, fræmerki fyrir merki og salt fyrir slembitölur út frá 16 baita UUID samtalsins.
- `ObfsKey::peek_session_id(pkt)`: endurheimtir `session_id()` úr 20 baita pakkaaufhorði án þess að losa hleðsluna.
- `seal_in_place` / `seal_into`: búa til stefnumarkaða nonce, XOR-lyklastraum og 32 bita merki í `ihash`-stílnum; þegar `ObfsMode` virkjar AEAD bætast einnig við `seal_aead_in_place`, `seal_aead256_in_place` og `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: votta samtalsauðkennið og 32 bita merkið og fjarlægir ofblandinguna á staðnum.
- `open_in_place_table`: bætir við stefnumörkum og endurpökkunarskrá fyrir fleiri sendendur við framangreinda vottun. Hentar þjóni sem vill endurnýta eina skrá fyrir ítrótarleiðir sama samtals.

### `ObfsLink` tengipakkari

Útfærir `AsyncLink<B>`-eiginleika [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- Sendi- og móttökuferlið fer fram á staðnum í `OwnedBuf` sem kallandinn skilar, með vottun án frekari steypluminnisúthlutunar.
- `recv_meta_bytes` afpakkar beint á `BytesMut` á staðnum, svo GRO-brot deila sömu móttökuminni; `try_recv_mmsg` vottar á staðnum og afhendir gögnin án flutnings með `RxMeta::head` og `buf_idx`.
- Með `new_aead`, `new_aead256`, `new_aead256_shared` og `new_aegis` má virkja AES-128-GCM, stefnumarkað AES-256-GCM með sameiginlegum hjólalyklum eða AEGIS-128L, og þeim samsvara `open_aead_in_place`, `open_aead256_in_place` og `open_aegis_in_place`.
- Allir smiðir virkja sjálfgefið stefnuvottun og 2048 bita glíðandi endurpökkunarglugga. Endurpökkunarskráin vex eftir þörfum frá 8 sendendum og nær yfir fjölleiðarflutning og gönggögnunarútsendingar þjónanna. `without_replay_guard` er aðeins notað til að slökkva á þessu þegar efri lag hefur þegar framkvæmt sams konar vottun.
- Allir smiðir nota `getrandom` til að úthluta hverju tengi sjálfstætt 23 bita sendandaauðkenni, svo systkinaleiðir í sama samtali deila ekki sama nonce; `with_tx_ctr` yfirskrifar aðeins neðri 40 bita pakkaröðun og skilar `mpath_link::Error::NonceExhausted` þegar hún teygist.
- Miðlar `send_many`-getu neðri tengisins og Linux GSO-hópsendingar.

## Ítarleg afkastamælingar

${ ./bench/detail.md }
