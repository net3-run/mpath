# Adatcsomagok rejtjelezése és demultiplexálása `ihash` alapján

`mpath-obfs` könnyűsúlyú áram-rejtjelezést, címkék integritás-ellenőrzését, valamint megosztott porton belüli `O(1)` munkamenet-útvonalazást biztosít a többutas továbbításhoz; a [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) segítségével bármely nullakopásos aszinkronos lánc közvetlenül beburkolható.

A protokoll két rögzített csomagfejet kínál: az `ihash` áram-rejtjelezési mód 20 bájtos (`wire_sid(8) | nonce(8) | tag(4)`), az AEAD módok (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) pedig 32 bájtosak (további 16 bájtos hitelesítési címkével); mindkettő támogatja az `O(1)` munkamenet-demultiplexálást a megosztott, rögzített portokon.

## Teljesítmény-összehasonlítás

${ ./bench/overview.md }

## Használat és interfészek

```rust
//! Példa az `ObfsKey` helyben végzett csomagolására, az `O(1)` munkamenet-azonosításra és a helyben végzett visszafejtésre.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // A tisztaszöveg helyben történő rejtjelezése, majd a rejtjelezési fej és az ellenőrző címke beírása az első 20 bájtba
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // A megosztott portú multiplexer a teljes munkamenetállapot megtartása nélkül is O(1) időben kinyerheti a munkamenet-azonosítót
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Az ellenőrző címke hitelesítése, majd a tisztaszöveg-rész helyben történő visszaállítása
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

A teljes kód az [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs) fájlban található.

### `ObfsKey` és keretformátum

- `ObfsKey::from_uuid(uuid)`: 16 bájtos munkamenet-UUID-ból állítja elő a munkamenet-útvonalazási azonosítót, a címke-szívmagot és a véletlenszám-sót.
- `ObfsKey::peek_session_id(pkt)`: a terhelés visszafejtése nélkül állítja vissza a `session_id()` értéket a 20 bájtos csomagfejből.
- `seal_in_place` / `seal_into`: `ihash` módban irány szerint megkülönböztetett nonce-t, XOR-kulcsfolyamot és 32 bites címkét generál; ha az `ObfsMode` AEAD módot engedélyez, további `seal_aead_in_place`, `seal_aead256_in_place` és `seal_aegis_in_place` függvényeket is biztosít.
- `open_in_place` / `open_shift`: hitelesíti a munkamenet-azonosítót és a 32 bites címkét, majd helyben végrehajtja a rejtjelezés visszavonását.
- `open_in_place_table`: a fenti hitelesítés mellett iránybitet és több küldőre vonatkozó újraküldési táblázatot is ellenőriz; alkalmas arra, hogy a szerver ugyanazon munkamenet roaming-útvonalai egy közös táblázatot használjanak.

### `ObfsLink` láncburkoló

A [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) `AsyncLink<B>` traitjét valósítja meg:

- A küldés és fogadás a hívó által visszaadott `OwnedBuf` területén történik helyben, további halmozott puffer allokálása nélkül.
- A `recv_meta_bytes` közvetlenül a `BytesMut` területén végzi a helyben történő visszafejtést, így a GRO-szegmensek ugyanazt a fogadási memóriaterületet osztják meg; a `try_recv_mmsg` helyben végzett hitelesítés után a `RxMeta::head` és a `buf_idx` segítségével nullamozgatással adja át az adatot.
- A `new_aead`, `new_aead256`, `new_aead256_shared` és `new_aegis` függvényekkel engedélyezhető az AES-128-GCM, a megosztott forgókulcsú, irányított AES-256-GCM vagy az AEGIS-128L; ezekhez megfelelően elérhető az `open_aead_in_place`, az `open_aead256_in_place` és az `open_aegis_in_place`.
- Minden konstruktor alapértelmezés szerint engedélyezi az irány-ellenőrzést és a 2048 bites csúszó újraküldési ablakot; az újraküldési táblázat 8 küldőtől indulva igény szerint bővül, lefedve a szerver többutas továbbítását és a tűzfal-átütési felderítések szétágazását. Csak akkor használható a `without_replay_guard` a kikapcsolásához, ha a felső réteg már hasonló ellenőrzést végzett.
- Minden konstruktor a `getrandom` segítségével minden egyes lánchoz külön, 23 bites küldőazonosítót rendel, így ugyanazon munkamenet testvérútvonalai nem osztanak meg nonce-t; a `with_tx_ctr` csak a csomag-szám alacsonyabb 40 bitjét írja felül, és annak kimerülésekor `mpath_link::Error::NonceExhausted` hibát jelez.
- Áttetszően továbbítja az alsóbb szintű lánc `send_many` és Linux GSO tömeges küldési képességeit.

## Teljesítményértékelés részletei

${ ./bench/detail.md }
