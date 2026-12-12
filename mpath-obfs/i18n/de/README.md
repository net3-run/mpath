# Paket-Obfuskierung und -Demultiplexing basierend auf `ihash`

`mpath-obfs` bietet leichtgewichtige Stream-Obfuskierung, Integritätsprüfung von Tags und `O(1)`-Session-Routing über einen geteilten Port für Multipath-Transport. Zusammen mit [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) kann jeder asynchrone Zero-Copy-Link direkt gekapselt werden.

Das Protokoll stellt zwei fixe Packet-Header bereit: Der `ihash`-Stream-Obfuskierungsmodus ist 20 Byte groß (`wire_sid(8) | nonce(8) | tag(4)`), der AEAD-Modus (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) ist 32 Byte groß (mit zusätzlichem 16-Byte-Authentifizierungstag). Beide unterstützen `O(1)`-Session-Demultiplexing über einen festen geteilten Port.

## Performance-Vergleich

${ ./bench/overview.md }

## Verwendung und Schnittstellen

```rust
//! Demonstriert in-place-Verpackung mit `ObfsKey`, `O(1)`-Session-Erkennung und in-place-Entpackung.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Verarbeitet Klartext in-place und schreibt den Obfuskierungs-Header und das Prüfungs-Tag in die ersten 20 Bytes
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Der Shared-Port-Multiplexer extrahiert die Session-Kennung in O(1), ohne den gesamten Session-Zustand halten zu müssen
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Prüft das Tag und stellt den Klartext-Slice in-place wieder her
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Der vollständige Code befindet sich in [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` und Frame-Format

- `ObfsKey::from_uuid(uuid)`: Leitet Session-Routing-ID, Tag-Saat und Zufalls-Salz aus der 16-Byte-Session-UUID ab.
- `ObfsKey::peek_session_id(pkt)`: Stellt `session_id()` aus dem 20-Byte-Packet-Header wieder her, ohne die Nutzlast zu entschlüsseln.
- `seal_in_place` / `seal_into`: Erzeugt im `ihash`-Modus einen richtungsunterscheidenden Nonce, einen XOR-Schlüsselstrom und ein 32-Bit-Tag; Wenn `ObfsMode` AEAD aktiviert, stehen zusätzlich `seal_aead_in_place`, `seal_aead256_in_place` und `seal_aegis_in_place` zur Verfügung.
- `open_in_place` / `open_shift`: Prüft die Session-ID und das 32-Bit-Tag und deobfusziert in-place.
- `open_in_place_table`: Ergänzt die obigen Prüfungen um einen Richtungsbit und eine Multi-Sender-Wiedergabetabelle – ideal, damit der Server für Roaming-Pfade derselben Session eine gemeinsame Tabelle wiederverwenden kann.

### `ObfsLink`-Link-Wrapper

Implementiert das `AsyncLink<B>`-Trait von [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- Senden und Empfangen werden in-place im vom Aufrufer zurückerstatteten `OwnedBuf` verarbeitet und geprüft – es werden keine zusätzlichen Heap-Buffer allokiert.
- `recv_meta_bytes` entpackt direkt in-place auf `BytesMut`; GRO-Segmente teilen sich denselben Empfangs-Speicherblock; `try_recv_mmsg` validiert in-place und übergibt anschließend ohne Kopierung über `RxMeta::head` und `buf_idx`.
- Über `new_aead`, `new_aead256`, `new_aead256_shared` und `new_aegis` lassen sich AES-128-GCM, richtungsunterscheidendes AES-256-GCM mit gemeinsamem Runden-Schlüssel oder AEGIS-128L aktivieren; entsprechend stehen `open_aead_in_place`, `open_aead256_in_place` und `open_aegis_in_place` bereit.
- Alle Konstruktoren aktivieren standardmäßig die Richtungsprüfung und ein 2048-Bit-Gleitfenster für den Replay-Schutz; die Replay-Tabelle wächst ab 8 Sendern bedarfsgesteuert und deckt das Server-Fan-out für Multipath und Hole-Punching-Erkundungen ab. Deaktiviert mit `without_replay_guard` nur, wenn die obere Schicht eine gleichwertige Prüfung bereits durchführt.
- Alle Konstruktoren vergeben über `getrandom` für jeden Link eine eindeutige 23-Bit-Sender-ID, sodass Schwesternpfade innerhalb derselben Sitzung keine Nonces wiederverwenden; `with_tx_ctr` überschreibt ausschließlich die niedrigen 40 Bit der Paketnummer und liefert bei Erschöpfung `mpath_link::Error::NonceExhausted`.
- Leitet `send_many` des zugrunde liegenden Links und die Linux-GSO-Stapel-Sende-Fähigkeit durch.

## Leistungsbewertung im Detail

${ ./bench/detail.md }
