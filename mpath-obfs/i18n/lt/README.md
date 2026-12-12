# Duomenų paketų konfuzija ir demultipleksavimas remiantis `ihash`

`mpath-obfs` suteikia lengvą srautų konfuziją, žymų vientisumo patikrą ir bendrojo uosto `O(1)` sesijų maršrutizavimą kelių kelių perdavimui. Kartu su [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) jis gali tiesiogiai apgaubti bet kurį nulinio kopijavimo asinchroninį kanalą.

Protokolas siūlo dvi fiksuotas paketų antraštes: `ihash` srauto konfuzijos režimas užima 20 baitų (`wire_sid(8) | nonce(8) | tag(4)`), o AEAD režimas (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) – 32 baitus (su papildomu 16 baitų autentifikavimo žymeniu). Abu režimai palaiko `O(1)` sesijų demultipleksavimą naudojant bendrąjį fiksuotą uostą.

## Našumo palyginimas

${ ./bench/overview.md }

## Naudojimas ir sąsajos

```rust
//! ! Pavyzdžiame `ObfsKey` vietoje supakavimą, `O(1)` sesijų atpažinimą ir vietoje išpakavimą.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Konfuzuojame atvirąjį tekstą vietoje ir 20 pirmųjų baitų įrašome konfuzijos antraštę bei patikros žymenį
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Bendrojo uosto multiplexeris gali `O(1)` išgauti sesijos identifikatorių neturėdamas visos sesijos būsenos
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Patikriname žymenį ir vietoje atkuriame atvirojo teksto skiltinį
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Visą kodą rasite [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` ir kadrų formatas

- `ObfsKey::from_uuid(uuid)`: iš 16 baitų sesijos UUID išvedamas sesijos maršrutizavimo ID, žymos sėkla ir atsitiktinių skaičių druska.
- `ObfsKey::peek_session_id(pkt)`: nešifruojant naudos duomenų, iš 20 baitų antraštės atkuriamas `session_id()`.
- `seal_in_place` / `seal_into`: `ihash` režimu generuojami pagal kryptį skiriami nonce, XOR raktų srautas ir 32 bitų žymuo; įjungus `ObfsMode` AEAD, taip pat pateikiami `seal_aead_in_place`, `seal_aead256_in_place` ir `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: patikrinamas sesijos ID ir 32 bitų žymuo, o duomenys vietoje atkonfuzuojami.
- `open_in_place_table`: prie pirmiau nurodytos patikros pridedamas krypties bitas ir kelių siuntėjų atkūrimo lentelė; tai tinka serveriui, kai tos pačios sesijos klajojimo keliai naudoja vieną lentelę.

### `ObfsLink` kanalo apgaubtuvas

Įgyvendina [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) `AsyncLink<B>` savybę:

- Siuntimo ir priėmimo procesai atliekami vietoje, naudojant kviečiamojo grąžintą `OwnedBuf`, be papildomos krūvos buferių allokacijos.
- `recv_meta_bytes` vietoje išpakuoja duomenis tiesiogiai `BytesMut`, o GRO segmentai dalijasi ta pačia priėmimo atmintimi; `try_recv_mmsg` vietoje atlikęs patikrą per `RxMeta::head` ir `buf_idx` perduoda duomenis be perkėlimo.
- Naudojant `new_aead`, `new_aead256`, `new_aead256_shared` ir `new_aegis` galima įjungti AES-128-GCM, kryptinį AES-256-GCM su bendru rato raku arba AEGIS-128L; atitinkamai pateikiami `open_aead_in_place`, `open_aead256_in_place` ir `open_aegis_in_place`.
- Visi konstruktoriai pagal nutylėjimą įjungia krypties patikrą ir 2048 bitų slenkamąją atkūrimo langą; atkūrimo lentelė plečiama pagal poreikį nuo 8 siuntėjų, aprėpdama serverio kelių kelių ir „hole punching" aptikimo išsklaidymą. `without_replay_guard` galima išjungti tik tada, kai aukštesnis lygis jau atliko tokią pačią patikrą.
- Visi konstruktoriai, naudodami `getrandom`, kiekvienam kanalui skiria nepriklausomą 23 bitų siuntėjo ID, kad tos pačios sesijos giminaičių keliai nebesinaudotų tuo pačiu nonce; `with_tx_ctr` perrašo tik 40 apatinių paketo sekos numerio bitų, o juos išnaudojus grąžinama `mpath_link::Error::NonceExhausted`.
- Perduoda žemesnio lygio kanalo `send_many` ir Linux GSO masinio siuntimo galimybes.

## Išsamūs našumo vertinimo duomenys

${ ./bench/detail.md }
