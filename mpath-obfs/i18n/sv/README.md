# Paketförvirring och demultiplexering baserad på `ihash`

`mpath-obfs` ger multipath-överföring lättviktsströmförvirring, kontroll av taggintegritet samt `O(1)`-samtalsrouting för delade portar. Tillsammans med [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) kan den direkt kapsla in valfri asynkron länk med nollkopiering.

Protokollet tillhandahåller två fasta paketrubriker: `ihash`-strömförvirringsläget är 20 byte (`wire_sid(8) | nonce(8) | tag(4)`), AEAD-läget (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) är 32 byte (med ytterligare en 16-byte autentiseringstagg). Båda stöder `O(1)`-demultiplexering av samtal över delade fasta portar.

## Prestandajämförelse

${ ./bench/overview.md }

## Användning och gränssnitt

```rust
//! Demonstrerar in-place-paketering med `ObfsKey`, `O(1)`-samtalsidentifiering och in-place-avpaketering.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Förvirrar klartext in situ och skriver en förvirrad rubrik samt kontrolltagg i de första 20 bytena.
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // En delad port-multiplexer kan extrahera samtalsidentifieraren i O(1) utan att behöva hålla hela samtalsstatusen.
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Kontrollerar taggen och återställer klartextsnittet in situ.
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Hela koden finns i [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` och ramformat

- `ObfsKey::from_uuid(uuid)`: härleder samtalsroutnings-ID, taggfrö och nonce-salt från en 16-byte sessions-UUID.
- `ObfsKey::peek_session_id(pkt)`: återställer `session_id()` från den 20-byte stora paketrubriken utan att dekryptera nyttolasten.
- `seal_in_place` / `seal_into`: genererar riktningsskiljande nonce, XOR-nyckelström och en 32-bitars tagg i `ihash`-läge. När `ObfsMode` aktiverar AEAD tillhandahålls även `seal_aead_in_place`, `seal_aead256_in_place` och `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: kontrollerar samtals-ID och 32-bitars tagg samt avförvirrar data in situ.
- `open_in_place_table`: lägger till riktbitar och en multi-sender-replay-tabell ovanför de nämnda kontrollerna, vilket är lämpligt för servrar som återanvänder en enda tabell för en samtals olika roaming-sökvägar.

### `ObfsLink`-länkkapsling

Implementerar `AsyncLink<B>`-egenskapen från [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- Skickning och mottagning hanteras in situ inom en `OwnedBuf` som anroparen tillhandahåller, utan extra allokering av heapbuffertar.
- `recv_meta_bytes` avpaketerar direkt in situ i en `BytesMut`, och GRO-segment delar samma mottagningsminne. `try_recv_mmsg` verifierar in situ och levererar sedan data utan flyttning via `RxMeta::head` och `buf_idx`.
- Genom `new_aead`, `new_aead256`, `new_aead256_shared` och `new_aegis` kan AES-128-GCM, riktad AES-256-GCM med delade omgångsnycklar eller AEGIS-128L aktiveras, med motsvarande `open_aead_in_place`, `open_aead256_in_place` och `open_aegis_in_place`.
- Alla konstruktörer aktiverar som standard riktverifiering och ett 2048-bitars glidande replay-fönster. Replay-tabellen växer vid behov från 8 avsändare och täcker servrars multipath- och hole-punching-utstrålning. Använd endast `without_replay_guard` för att inaktivera den om det överordnade lagret redan utför motsvarande kontroller.
- Alla konstruktörer använder `getrandom` för att tilldela ett unikt 23-bitars avsändar-ID till varje länk, så att syskonsökvägar inom samma samtal inte återanvänder nonce. `with_tx_ctr` skriver endast över de nedre 40 bitarna av paketsekvensnumret och returnerar `mpath_link::Error::NonceExhausted` när numret tar slut.
- Genomför den underliggande länkens `send_many` och Linux GSO:s batchskickningskapacitet transparent.

## Detaljerad prestandautvärdering

${ ./bench/detail.md }
