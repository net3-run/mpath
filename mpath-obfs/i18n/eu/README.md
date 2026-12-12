# `ihash`-n oinarritutako paketeen nahasketa eta desmultiplexazioa

`mpath-obfs`-k bide anitzeko transmisiorako fluxu-nahasketa arina, etiketen osotasun-egiaztapena eta portu partekatuetako `O(1)` saio-bideratzea eskaintzen ditu; [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) tresnarekin batera, edozein zero-kopiako bide asinkrono zuzenean enkapsulatu daiteke.

Protokoloak bi zati-izenburu finko eskaintzen ditu: `ihash` fluxu-nahasketa moduak 20 byte ditu (`wire_sid(8) | nonce(8) | tag(4)`), eta AEAD moduak (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) 32 byte (16 byteko egiaztapen-etiketa gehigarriarekin). Biak dira portu finko partekatuetako `O(1)` saio-desmultiplexazioa onartzen.

## Errendimendu-konparazioa

${ ./bench/overview.md }

## Erabilera eta interfazeak

```rust
//! `ObfsKey`-ren tokian bertan paketatzearen, `O(1)` saio-identifikazioaren eta tokian bertan deskontuaren adibidea.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Testu argia tokian bertan nahasi, eta lehen 20 byteetan nahasketa-izenburua eta egiaztapen-etiketa idatzi
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Portu partekatuaren birkontzailerak saio-identifikatzailea `O(1)` konmutazioan atera dezake saioaren egoera osoa gorde gabe
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Egiaztatu etiketa eta berreskuratu testu argiaren zatia tokian bertan
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Kode osoa [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs) fitxategian dago.

### `ObfsKey` eta markaren formatua

- `ObfsKey::from_uuid(uuid)`: 16 byteko saio-UUID batetik saio-bideratze-IDa, etiketa-hazia eta ausazko zenbakiaren gatz-a ateratzen du.
- `ObfsKey::peek_session_id(pkt)`: 20 byteko zati-izenburutik `session_id()` berreskuratzen du, zama erabilgarria deszifratu gabe.
- `seal_in_place` / `seal_into`: `ihash` moduan norabidearen arabera bereizitako nonce-a, XOR bidezko giltza-fluxua eta 32 biteko etiketa sortzen ditu; `ObfsMode`-k AEAD aktibatzen duenean, `seal_aead_in_place`, `seal_aead256_in_place` eta `seal_aegis_in_place` ere eskaintzen ditu.
- `open_in_place` / `open_shift`: saio-IDa eta 32 biteko etiketa egiaztatzen ditu, eta tokian bertan nahasketa kentzen du.
- `open_in_place_table`: aurreko egiaztapenean norabide-bit bat eta bidaltzaile anitzeko berruntze-taula gehitzen ditu; zerbitzari batek saio bereko bide ibiltariak taula bakar batean birkonbinatzeko egokia da.

### `ObfsLink` bide-enkapsulatzailea

[mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) liburutegiko `AsyncLink<B>` ezaugarria betetzen du:

- Bidalketa eta jasotze-prozesuak deitzaileak itzulitako `OwnedBuf` barruan egiten dira tokian
- `recv_meta_bytes` funtzioak `BytesMut`-en inguruan tokian bertan deskonprimatzen du; GRO segmentuek harte-memoria bloke bera partekatzen dute; `try_recv_mmsg` funtzioak tokian bertan egiaztatu ondoren, `RxMeta::head` eta `buf_idx` bidez kopiatu gabe entregatzen du.
- `new_aead`, `new_aead256`, `new_aead256_shared` eta `new_aegis` funtzioen bidez, AES-128-GCM, giltza partekatutako AES-256-GCM norabidekoa edo AEGIS-128L gaitu daitezke; hauen arabera, `open_aead_in_place`, `open_aead256_in_place` eta `open_aegis_in_place` funtzioak eskaintzen dira.
- Sortzaile guztiek berez gaitzen dute norabide-egiaztapena eta 2048 biteko erreprodukzio-leixoko leihatila mugikorra; erreprodukzio-taulak 8 `sender`-rekin hasten da eta beharrezkoa denetan handitzen da, zerbitzariaren bide anitzeko komunikazioa eta zulo-iragazketa detekzioaren fan-outa estaltzeko. `without_replay_guard` funtzioa ixteko soilik erabili behar da, goiko geruzak egiaztapen bera egin badu.
- Sortzaile guztiek `getrandom` baliatzen dute bide bakoitzerako 23 biteko bidaltzaile-ID independente bat esleitzeko, saio bereko bide anaiak nonce bera berrerabili ez dezan; `with_tx_ctr` funtzioak beheko 40 biteko pakete-zenbakia soilik gainidazten du, eta agortzean `mpath_link::Error::NonceExhausted` errorea itzultzen du.
- Beheko geruzako bideen `send_many` eta Linux GSOren bidalketa masiboko gaitasuna zuzenki pasatzen ditu.

## Errendimendu-ebaluazioaren xehetasunak

${ ./bench/detail.md }
