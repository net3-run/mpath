# Pakettoverraskning og demultiplexering baseret på `ihash`

`mpath-obfs` tilbyder letvægtsstrømoverraskning, integritetskontrol af tags samt `O(1)`-sessionsroutning på delte porte til multipath-transmission. Sammen med [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) kan det direkte pakkes ind i enhver asynkron zero-copy-link.

Protokollen understøtter to faste pakkehoveder: `ihash`-strømoverraskningsmodus bruger 20 bytes (`wire_sid(8) | nonce(8) | tag(4)`), mens AEAD-modus (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) bruger 32 bytes (med yderligere 16 bytes til autenticitetstag). Begge understøtter `O(1)`-sessionsdemultiplexering på delte faste porte.

## Sammenligning af ydeevne

${ ./bench/overview.md }

## Brug og grænseflader

```rust
//! Demonstrerer in-place-pakning med `ObfsKey`, `O(1)`-sessionsidentifikation og in-place-udpakning.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Overrask klartekst in-place og skriv overraskningshoved samt kontroltag i de første 20 bytes
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // En multiplexer på delte porte kan udlede sessionsidentifikatoren i O(1) uden at skulle bevare den fulde sessionstilstand
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Kontrollér tagget og gendan klartekstsektionen in-place
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Se den fulde kode i [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` og frameformat

- `ObfsKey::from_uuid(uuid)`: Udleder sessionsroutnings-ID, tagsæd og nonce-salt ud fra en 16-byte sessions-UUID.
- `ObfsKey::peek_session_id(pkt)`: Gendanner `session_id()` fra det 20-byte pakkehoved uden at dekryptere payloaden.
- `seal_in_place` / `seal_into`: Genererer retningsskilende nonce, XOR-nøglestrøm og et 32-bit tag i `ihash`-modus. Når `ObfsMode` aktiverer AEAD, tilbydes desuden `seal_aead_in_place`, `seal_aead256_in_place` og `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: Kontrollér sessions-ID og 32-bit tag, og fjern overraskningen in-place.
- `open_in_place_table`: Føjer ovenstående kontrol en retningsbit og en replay-tabel til flere afsendere, hvilket egner sig til, at serveren genbruger én tabel til en sessions roamingruter.

### `ObfsLink`-linkindpakning

Implementerer `AsyncLink<B>`-egenskaben fra [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- Sendning og modtagelse behandles in-place i den `OwnedBuf`, som kalderen stiller til rådighed, uden yderligere allokering af heapbuffere.
- `recv_meta_bytes` udpakker direkte in-place i `BytesMut`, mens GRO-segmenter deler samme modtagelsesminde; `try_recv_mmsg` validerer in-place og leverer dataene uden flytning via `RxMeta::head` og `buf_idx`.
- Med `new_aead`, `new_aead256`, `new_aead256_shared` og `new_aegis` kan AES-128-GCM, retningsbestemt AES-256-GCM med delte rullerende nøgler eller AEGIS-128L aktiveres, og der tilbydes tilsvarende `open_aead_in_place`, `open_aead256_in_place` og `open_aegis_in_place`.
- Alle konstruktorer aktiverer som standard retningskontrol og et glidende replayvindue på 2048 bit. Replay-tabellen udvides efter behov fra 8 afsendere og dækker dermed serverens multipath- og hole-punching-fanout. Brug kun `without_replay_guard` til at deaktivere den, hvis det øverste lag allerede udfører tilsvarende kontrol.
- Alle konstruktorer tildeler via `getrandom` en unik 23-bit afsender-ID til hvert link, så søsterruter i samme session ikke genbruger nonce. `with_tx_ctr` overskriver kun de nederste 40 bit af pakkerækkenummeret og returnerer `mpath_link::Error::NonceExhausted`, når værdien løber tør.
- Videresender linklagets `send_many` og Linux GSO's mulighed for batchsendning.

## Detaljer om ydeevneevaluering

${ ./bench/detail.md }
