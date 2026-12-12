# Packetobfuscatie en demultiplexing op basis van `ihash`

`mpath-obfs` biedt lichtgewicht streamobfuscatie, tag-integriteitscontrole en `O(1)`-sessierouting over een gedeelde poort voor multipath-overdracht; in combinatie met [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) kan het elke zero-copy async-link direct inpakken.

Het protocol biedt twee vaste packetheaders: de `ihash`-streamobfuscatiemodus is 20 bytes (`wire_sid(8) | nonce(8) | tag(4)`), de AEAD-modus (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) is 32 bytes (met een extra 16-byte autenticatietag); beide ondersteunen `O(1)`-sessiedemultiplexing onder een gedeelde vaste poort.

## Prestatievergelijking

${ ./bench/overview.md }

## Gebruik en interface

```rust
//! Toont `ObfsKey` in-place packetafhandeling, `O(1)`-sessieherkenning en in-place ontpakking.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Obfustificeert het plaintext in-place en schrijft in de eerste 20 bytes de obfuscatieheader en verificatietag
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // De gedeelde poortdemultiplexer kan de sessie-identificatie in O(1) extraheren zonder volledige sessiestatus te bewaren
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Controleert de tag en herstelt het plaintext-slice in-place
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Volledige code in [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` en frameformaat

- `ObfsKey::from_uuid(uuid)`: leidt de sessieroutings-ID, tag-zaad en random-salt af uit de 16-byte sessie-UUID.
- `ObfsKey::peek_session_id(pkt)`: herstelt `session_id()` uit de 20-byte packetheader zonder de payload te decoderen.
- `seal_in_place` / `seal_into`: genereert in `ihash`-modus een richtingsondercheidende nonce, XOR-keystream en 32-bit tag; wanneer `ObfsMode` AEAD inschakelt, biedt het ook `seal_aead_in_place`, `seal_aead256_in_place` en `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: valideert de sessie-ID en 32-bit tag en deobfusticeert in-place.
- `open_in_place_table`: voegt bovenstaande validaties een richtingsbit en multi-zender-replay-tabel toe, geschikt voor een server die een tabel hergebruikt voor roaming-paden van dezelfde sessie.

### `ObfsLink` linkverpakter

Implementeert de `AsyncLink<B>`-trait van [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- Zenden en ontvangen worden in-place verwerkt en gevalideerd binnen de aan de oproeper teruggewezen `OwnedBuf`, zonder extra heap-bufferallocatie.
- `recv_meta_bytes` ontpakt in-place op `BytesMut`; GRO-segmenten delen hetzelfde ontvingtgeheugen; `try_recv_mmsg` valideert in-place en levert zero-copy uit via `RxMeta::head` en `buf_idx`.
- Via `new_aead`, `new_aead256`, `new_aead256_shared` en `new_aegis` kunnen AES-128-GCM, richtingsgerichte AES-256-GCM met gedeelde rond-sleutel of AEGIS-128L worden ingeschakeld, met respectievelijk `open_aead_in_place`, `open_aead256_in_place` en `open_aegis_in_place`.
- Alle constructoren schakelen standaard richtingscontrole en een 2048-bit glijdende replay-venster in; de replay-tabel groeit vanaf 8 zenders naar behoefte, dekkend voor servermultipath en hole-punching probe-fan-out. Sluit alleen met `without_replay_guard` uit als de bovenliggende laag gelijke controles uitvoert.
- Alle constructoren alloceren via `getrandom` een onafhankelijke 23-bit zender-ID per link, zodat zusterpadden van dezelfde sessie geen nonce hergebruiken; `with_tx_ctr` overschrijft alleen de lage 40 bits packetvolgorde en geeft bij uitputting `mpath_link::Error::NonceExhausted` terug.
- Doorlaat de `send_many`- en Linux GSO-batchzendsfunctionaliteit van de onderliggende link.

## Prestatietestdetails

${ ./bench/detail.md }
