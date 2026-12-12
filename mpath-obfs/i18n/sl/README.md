# Zamegljevanje paketov in razmnoževanje na podlagi `ihash`

`mpath-obfs` za večpotno prenašanje zagotavlja lahko zamegljevanje tokov, preverjanje celovitosti oznak ter usmerjanje sej `O(1)` prek skupnih vrat. V kombinaciji z [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) lahko neposredno ovije katero koli asinhrono povezavo brez kopiranja podatkov.

Protokol ponuja dve vrsti fiksnih paketnih glav: način zamegljevanja tokov `ihash` ima 20 bajtov (`wire_sid(8) | nonce(8) | tag(4)`), AEAD način (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) pa 32 bajtov (dodatno nosi 16-bajtovno avtentikacijsko oznako); oboje podpira `O(1)` demultipleksiranje sej na skupnem fiksnem vratu.

## Primerjava zmogljivosti

${ ./bench/overview.md }

## Uporaba in vmesnik

```rust
//! Prikazuje lokalno pakiranje s `ObfsKey`, prepoznavanje sej v `O(1)` in lokalno razpakiranje.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Lokalno zamegli raven tekst in v prvih 20 bajtih zapiše zamegljeno glavo ter kontrolno oznako.
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Množilnik skupnega vratu lahko brez shranjevanja celotnega stanja seje v `O(1)` izvleče identifikator seje.
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Preveri kontrolno oznako in lokalno obnovi rez ravnega teksta.
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Celotna koda je na voljo v [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` in format okvirjev

- `ObfsKey::from_uuid(uuid)`: iz 16-bajtovnega UUID-ja seje izpelje ID usmerjanja seje, seme oznake in sol za naključnost.
- `ObfsKey::peek_session_id(pkt)`: brez dešifriranja bremena iz 20-bajtovne paketne glave obnovi `session_id()`.
- `seal_in_place` / `seal_into`: v načinu `ihash` ustvari smerovno ločljiv nonce, XOR ključni tok in 32-bitno oznako; ko je `ObfsMode` vklopljen za AEAD, so na voljo tudi `seal_aead_in_place`, `seal_aead256_in_place` in `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: preveri ID seje in 32-bitno oznako ter lokalno odstrani zameglitev.
- `open_in_place_table`: poleg zgoraj omenjenega preverjanja doda smerovni bit in tabelo ponovitev za več pošiljateljev; primeren za strežniško ponovno uporabo iste tabele za roving poti iste seje.

### Ovojnik povezave `ObfsLink`

Uresničuje lastnost `AsyncLink<B>` iz [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- Postopka pošiljanja in sprejemanja v `OwnedBuf`, ki ga vrne klicelec, lokalno obdelata in preverjata brez dodatne alokacije kupnega pomnilnika.
- `recv_meta_bytes` neposredno lokalno razpakira v `BytesMut`; odseki GRO delijo isti sprejemni pomnilnik. `try_recv_mmsg` po lokalnem preverjanju brez premikanja preda prek `RxMeta::head` in `buf_idx`.
- Preko `new_aead`, `new_aead256`, `new_aead256_shared` in `new_aegis` je mogoče omogočiti AES-128-GCM, usmerjeni AES-256-GCM s skupnimi krožnimi ključi ali AEGIS-128L; ustrezno pa so na voljo tudi `open_aead_in_place`, `open_aead256_in_place` in `open_aegis_in_place`.
- Vsi konstruktorji privzeto omogočijo preverjanje usmeritve in 2048-bitno drseče okno za ponovno predvajanje; tabela ponovnega predvajanja se po potrebi povečuje od 8 pošiljateljev naprej ter pokriva večpotno delovanje in fan-out za zaznavanje prebijanja pregrad na strežniški strani. Izklopite z `without_replay_guard` le, ko višja plast že izvaja enakovredno preverjanje.
- Vsi konstruktorji prek `getrandom` vsaki povezavi dodelijo samostojen 23-bitni pošiljateljski ID, da sorodne poti v isti seji ne ponovno uporabljajo nonceja; `with_tx_ctr` prepiše le spodnjih 40 bitov zaporedne številke paketa, ob izčrpanju pa vrne `mpath_link::Error::NonceExhausted`.
- Posreduje `send_many` in Linux GSO zmogljivost za masovno pošiljanje spodnje povezave.

## Podrobnosti ocenjevanja zmogljivosti

${ ./bench/detail.md }
