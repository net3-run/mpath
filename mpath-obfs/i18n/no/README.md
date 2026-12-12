# Pakettforvirring og demultering basert på `ihash`

`mpath-obfs` tilbyr lettvint strømforvirring for flerveisoverføring, integritetskontroll av tagger og `O(1)`-samtaleruting over delte porter. Sammen med [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) kan det pakke inn enhver asynkron nullkopieringslenke.

Protokollen tilbyr to faste pakkehoder: `ihash`-strømforvirring er 20 byte (`wire_sid(8) | nonce(8) | tag(4)`), AEAD-modus (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) er 32 byte (med ekstra 16 byte autentiseringstag). Begge støtter `O(1)`-demultering av samtaler over delte, faste porter.

## Ytelsessammenligning

${ ./bench/overview.md }

## Bruk og grensesnitt

```rust
//! Demonstrerer pakking på stedet, `O(1)`-samtalegjenkjenning og udpakking på stedet for `ObfsKey`.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Forvirrer klartekst på stedet og skriver forvirringshode og kontrolltag til de første 20 byteene
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // En gjenbruker for delte porter kan hente samtaleidentifikatoren i `O(1)` uten å beholde hele samtalestatusen
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Kontrollerer taggen og gjenoppretter klartekstsnittet på stedet
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Se [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs) for fullstendig kode.

### `ObfsKey` og rammformat

- `ObfsKey::from_uuid(uuid)`: Avleder samtaleruter-ID, taggfrø og nonce-salt fra en 16-byte-samtale-UUID.
- `ObfsKey::peek_session_id(pkt)`: Gjenoppretter `session_id()` fra det 20-byte hodet uten å dekryptere nyttelasten.
- `seal_in_place` / `seal_into`: Genererer retningsskilte noncer, XOR-nøkkelstrømmer og 32-biters tagger i `ihash`-modus. Når `ObfsMode` aktiverer AEAD, tilbys dessuten `seal_aead_in_place`, `seal_aead256_in_place` og `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: Kontrollerer samtale-ID og 32-biters tagg og fjerner forvirringen på stedet.
- `open_in_place_table`: Legger til kontroll av retningbiten og en gjentakelsestabel for flere avsendere i tillegg til kontrollene ovenfor. Egner seg for servere som gjenbruker én tabel for ruter med roaming innenfor samme samtale.

### `ObfsLink`-lenkepakkning

Implementerer `AsyncLink<B>`-egenskapen i [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- Sende- og mottaksprosessen utføres og kontrolleres på stedet i en `OwnedBuf` som kallerleverandøren gir, uten ekstra bunkeallokeringer.
- `recv_meta_bytes` pakker ut data direkte i en `BytesMut` på stedet, slik at GRO-segmenter deler samme mottaksminne. `try_recv_mmsg` validerer på stedet og overleverer dataene uten kopiering via `RxMeta::head` og `buf_idx`.
- Med `new_aead`, `new_aead256`, `new_aead256_shared` og `new_aegis` kan AES-128-GCM, retningsskilt AES-256-GCM med delte rullerende nøkler eller AEGIS-128L aktiveres. Tilsvarende tilbys `open_aead_in_place`, `open_aead256_in_place` og `open_aegis_in_place`.
- Alle konstruktorene aktiverer som standard retningskontroll og et glidende gjentakelsesvindue på 2048 bit. Gjentakelsestabellen vokser ved behov fra 8 avsendere og dekker serverens flerveisruter og utstråling for hullslagingsdeteksjon. Bruk `without_replay_guard` bare dersom overordnede lag allerede utfører tilsvarende kontroll.
- Alle konstruktorene bruker `getrandom` til å tildele hver lenke en uavhengig 23-bit avsender-ID, slik at søsterlenker innenfor samme samtale ikke gjenbruker noncer. `with_tx_ctr` overskriver bare de 40 laveste bitene av pakketelleren og returnerer `mpath_link::Error::NonceExhausted` når telleren er uttømt.
- Videresender `send_many` og Linux GSOs batchsendeevne fra den underliggende lenken.

## Detaljer om ytelsesmålingene

${ ./bench/detail.md }
