# Laufzeitunabhängiger Datagram-Link

Definiert für die Transportschicht ein von der Sockelimplementierung entkoppeltes Link-Modell: `LinkAddr` / `LinkMeta` beschreiben Adresse, MTU und Fähigkeiten, `AsyncLink` / `OwnedBuf` beschreiben den asynchronen Send- und Empfangsvorgang mit Rückgabe des Pufferbesitzes.

Die Multipath-Engine wählt den Link anhand von `LinkAddr` aus und entscheidet anhand von `LinkCaps` über Stapelverarbeitung, GSO, ECN und MTU-Erkundung, ohne Kenntnis darüber zu benötigen, ob die Unterlage UDP, TCP, ein Relay oder eine Speicher-Schleife ist.

Das Kabelformat wird von [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) implementiert; der asynchrone Treiber kann an [hio](https://atomgit.com/net3/hio) angeschlossen werden.

## Verwendung und Schnittstellen

```rust
//! Demonstriert die Konstruktion sowie die bidirektionale Kodierung und Dekodierung von `LinkAddr` und `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Nach der Kodierung wird aus demselben Puffer dekodiert; die Adresse sollte vollständig wiederhergestellt werden
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Beim Binden des Links werden die statischen Metainformationen einmalig eingetragen
  let meta = LinkMeta {
    id: LinkId(1),
    kind: LinkKind::UdpV4,
    caps: LinkCaps::BATCH_SEND | LinkCaps::BATCH_RECV,
    mtu: 1472,
    gso_max_seg: 1,
    local: addr,
  };
  assert!(meta.kind.is_udp());
  Ok(())
}
```

### `LinkAddr` und `LinkMeta`

`LinkAddr` verwendet ein einheitliches Layout, um verschiedene Link-Adressen darzustellen: `kind`, `port_hint`, 16 Byte `ip` (IPv4 wird als `::ffff:a.b.c.d` gespeichert) und `scope_id`; die feste Kodierung umfasst `ADDR_WIRE_LEN` Byte.

`unspec(kind)` erzeugt eine Platzhalteradresse; `loopback_v4(port)` konstruiert eine IPv4-Loopback-Link-Adresse für `127.0.0.1`, die für Tests und Loopback-Benchmarks verwendet wird; `from_socket_addr` / `from_tcp_addr` konstruieren aus `SocketAddr`; `to_socket_addr` liefert nur für UDP/TCP-Adressen ein Ergebnis; `is_v4_mapped` prüft auf ein IPv4-Mapping-Präfix.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` prüfen, ob eine Adresse global routbar ist, wobei private Netzbereiche, CGNAT, Fake-IP, Loopback, Link-Local- und Dokumentationsadressen ausgeschlossen werden; `mpath-pubip` und `mpath-doh` verwenden diese Prüfungen gemeinsam.

`LinkMeta` ist eine nach dem Binden unveränderliche Beschreibung: die Link-Nummer `id`, der Typ `kind`, die Fähigkeiten `caps`, die maximale Paketgröße `mtu`, die maximale Anzahl von GSO-Segmenten `gso_max_seg` und die lokale Adresse `local`.

### Optionale IP-Kodierung und -Dekodierung

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` verwenden ein 1-Byte-Familienkennzeichen (`0` / `4` / `6`) plus 4/16 Byte Adressfeld, um optionale IPv4/IPv6-Endpunkte zu kodieren, was von den Steuerungsprotokollen von `bbb` und `msync` wiederverwendet wird.

### `LinkKind` und `LinkCaps`

`LinkKind` umfasst `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` und `Custom`; `is_udp` / `is_tcp` / `is_socket` dienen der Verzweigung.

`LinkCaps` ist ein `u16`-Fähigkeitsfeld:

- `BATCH_SEND` / `BATCH_RECV`: Stapelweiser Send- und Empfangsvorgang.
- `GSO` / `GRO`: Segmentierungs-Offloading beim Senden und Aggregation beim Empfangen.
- `ECN`: Lese- und Schreibzugriff auf ECN-Markierungen.
- `IPV6`: IPv6-Link.
- `LOCAL_ONLY`: Nur lokal verfügbar.
- `RELIABLE_STREAM`: Zuverlässiger, geordneter Stream-Transport; paketbezogene Wiederholungen und Staukontrolle werden übersprungen.
- `MULTIPLEX_RELAY`: Multiplex-Frame-Format für Relays.
- `MAY_FRAGMENT`: Fragmentierung kann nicht ausgeschlossen werden; die nach oben gerichtete MTU-Erkundung wird übersprungen.

### `RxMeta`

Metainformationen nach Empfangsschluss: `len` für die Anzahl der gültigen Bytes, `src` für die Gegenstellenadresse, `gso_seg` für die Anzahl der aggregierten Segmente, `ecn` für die ECN-Bits, `head` für den Offset des Klartextbeginns und `buf_idx` für den Slot-Index. `plain` erzeugt einen Standardwert ohne Offloading-Informationen.

### `AsyncLink` und `OwnedBuf`

`OwnedBuf` ist eine Besitzabstraktion für gepoolte Puffer: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (gibt `false` zurück, wenn der Speicher nicht ausreicht), `truncate`, `capacity` sowie optional `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` implementiert dieses Trait bereits.

`AsyncLink<B: OwnedBuf>` bindet nicht an eine Laufzeit; die zurückgegebenen Futures unterliegen keiner `Send`-Einschränkung:

- `meta`: Gibt `&LinkMeta` zurück.
- `send_to(dst, buf)` / `recv_from(buf)`: Gibt nach Senden oder Empfangen den Puffer zurück und liefert `(Ergebnis, buf)`.
- `recv_meta_from(buf)`: Empfängt zusammen mit `RxMeta`; `recv_meta_bytes` empfängt direkt in `BytesMut`, nicht unterstützte Backends geben `Unsupported` zurück.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: Nicht blockierende Schnellpfade; `None` bedeutet `WouldBlock` oder Nichtunterstützung.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: Reserviert Kopfraum, kapselt direkt vor Ort und sendet bereits vorbereitete Puffer.
