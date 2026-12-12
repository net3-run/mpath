# Pakettide segamine ja demultipleximine `ihash` alusel

`mpath-obfs` pakub mitmerajalisteks edastusteks kergendatud voo segamist, siltide terviklikkuse kontrolli ja jagatud portaali `O(1)` istungirouteerimist. Koos [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) saab sellega otse mähkida mis tahes nullkopiaga asünkroonse lingi.

Protokoll pakub kahte fikseeritud päisformaati: `ihash` voo segamise režiim on 20 baiti (`wire_sid(8) | nonce(8) | tag(4)`), AEAD režiim (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) on 32 baiti (lisaks 16-baidiline autentimissilt). Mõlemad toetavad jagatud fikseeritud portaalis `O(1)` istungite demultipleximist.

## Tootlikkuse võrdlus

${ ./bench/overview.md }

## Kasutamine ja liidesed

```rust
//! Näitab `ObfsKey` kohapealset pakendamist, `O(1)` istungituvastust ja kohapealset lagundamist.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Segab selget teksti kohapealselt ja kirjutab esimesse 20 baiti segamispäise ning kontrollildi
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Jagatud portaali multiplexer suudab O(1) abil tuvastada istungi tunnuse, ilma täielikku istungi olekut hoidmata
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Kontrollib silti ja taastab selge teksti lõigu kohapealselt
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Täielik kood: [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` ja raamivorming

- `ObfsKey::from_uuid(uuid)`: tuletub 16-baidilisest istungi UUID-st istungi routeerimis-ID, sildi seeme ja juhuslikkussool.
- `ObfsKey::peek_session_id(pkt)`: taastab `session_id()` 20-baidilisest päisest, ilma koormust dekrüpteerimata.
- `seal_in_place` / `seal_into`: `ihash` režiimis genereerib suunast sõltuva nonce'i, XOR-võtmevoo ja 32-bitise sildi; kui `ObfsMode` aktiveerib AEAD-i, pakub lisaks `seal_aead_in_place`, `seal_aead256_in_place` ja `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: kontrollib istungi ID-d ja 32-bitist silti ning eemaldab seguse kohapealselt.
- `open_in_place_table`: lisab eespool nimetatud kontrollidele suunabidi ja mitme saatja kordussaatmistabeli; sobib serverile, kes kasutab ühe istungi rändrajasid ühe tabeliga.

### `ObfsLink` lingimähe

Rakendab [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) `AsyncLink<B>` omadust:

- Saatmise ja vastuvõtmise käigus toimub töötlemine ja kontroll kutsuvalt tagasi antud `OwnedBuf` sees kohapealselt, ilma lisand heap-puhtri eraldamata.
- `recv_meta_bytes` dekodeerib kohapealselt otse `BytesMut`-is; GRO segmentid jagavad sama vastuvõtmismälu. `try_recv_mmsg` kontrollib kohapealselt ja edastab nullkopiaga läbi `RxMeta::head` ja `buf_idx`.
- `new_aead`, `new_aead256`, `new_aead256_shared` ja `new_aegis` võimaldavad aktiveerida AES-128-GCM-i, jagatud ringvõtmega suunalise AES-256-GCM-i või AEGIS-128L-i; vastavalt pakutakse `open_aead_in_place`, `open_aead256_in_place` ja `open_aegis_in_place`.
- Kõik konstruktorid aktiveerivad vaikimisi suunakontrolli ja 2048-bitise libiseva kordussaatmisakna. Kordussaatmistabel kasvab vajadusel alates 8 saatjast ning katleb serveri mitmerajalist edastust ja läbipuurimise avastamist. `without_replay_guard` tuleb kasutada ainult siis, kui ülemine kiht on juba samaväärset kontrolli teinud.
- Kõik konstruktorid eraldavad `getrandom` abil igale lingile iseseisva 23-bitilise saatja-ID, et sama istungi kõrvalrajad ei jagaks nonce'i. `with_tx_ctr` kirjutab üle ainult madalama 40 bitti pakettiseerianumbrist; ammendudes tagastatakse `mpath_link::Error::NonceExhausted`.
- Edastab läbipaistvalt aluslingi `send_many` ja Linuxi GSO partii-edastuse võimalused.

## Tootlikkuse hindamise üksikasjad

${ ./bench/detail.md }
