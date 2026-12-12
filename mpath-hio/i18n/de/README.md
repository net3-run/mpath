# Mehrpfad-Transfer-Adaptierungsschicht auf hio-Basis

`mpath-hio` schließt die sans-I/O-[mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)-Sitzungen an die [hio](https://atomgit.com/net3/hio)-Laufzeitumgebung an.

Eine Reactor-Task hält den Sitzungszustand, mehrere Sende-/Empfangs-Tasks treiben die zugrunde liegenden Links an und Thread-übergreifende Aufrufer kommunizieren über einen begrenzten Shard-Handle mit dem Reactor. Dieses Crate dient ausschließlich der Anpassung: Zero-Copy-Seitenpool, UDP/TCP-Transport, geteilter Port-Multiplexing und Punch-Host – ohne die Laufzeit und das Scheduling von hio erneut zu implementieren.

## Leistungsvergleich

${ ./bench/overview.md }

## Verwendung und Schnittstellen

```rust
//! Demonstriert das Aufbauen einer zweigefachten UDP-Mehrpfad-Sitzung in der hio-Laufzeitumgebung und das Senden eines Streams.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Der Server bindet zwei UDP-Links an Port 0; der Port wird erst nach accept tatsächlich belegt
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Der Client bindet zwei Links an derselben Adresse und baut zwei symmetrische Pfade mit der tatsächlichen Serveradresse auf
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Öffnet einen geordneten Highspeed-Stream und schließt die Schreibrichtung unmittelbar nach dem Senden mit FIN
    let stream = client
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;
    client
      .handle()
      .send(stream, Bytes::from_static(b"hello mpath-hio"), true)
      .await?;

    let chunk = server
      .handle()
      .recv()
      .await
      .ok_or_else(|| io::Error::other("no chunk"))?;
    println!("{} Bytes empfangen", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Den vollständigen Code finden Sie unter [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` und `LocalSlabPool`

`SlabPage` ist eine wiederverwendbare Seite aus einem thread-lokalen Arena; `SLAB_CAP` beträgt 2 KiB. Sie implementiert `mpath_link::OwnedBuf` und nutzt einen Head-Cursor zur Erfassung reservierten Raums:

- `clear` / `copy_from` / `try_copy_from`: Überschreibt den neuen Inhalt in derselben Speicherregion.
- `reserve_head` / `advance` / `unadvance`: Reserviert bzw. gibt den Kopf in der Platz am Link frei, ohne die Nutzdaten zu verschieben.
- `prepare_for_rx` / `prepare_len`: Richtet Länge und schreibbare Bereiche vor dem Empfang her.

`LocalSlabPool::new(prealloc)` reserviert die Arena vor, `take` ruft die Standardseite ab, `take_for(cap)` ruft die kleinste Seite ab, die `cap` aufnehmen kann, `SlabPage` wird bei `Drop` sofort in den Pool zurückgegeben, `trim_idle_rss` gibt bei Inaktivität physische Seiten an das System zurück.

### UDP- und TCP-Transport

`HioUdpLink` kapselt einen optimierten UDP-Socket und implementiert `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: Einzel-Socket oder sequenzieller Port-Pool.
- `bind_reuse_port`: Ermöglicht die Portfreigabe unter mehreren Worker-Kernen; die Verteilung erfolgt kernelseitig pro Flow.
- Bei der Konstruktion werden GSO und Linux `UDP_GRO` erkannt; `with_mtu` überschreibt den angekündigten Pfad-MTU.
- `set_ttl` setzt die IPv4-TTL bzw. die IPv6-Hop-Zahl; `set_ecn` schaltet die ausgehende ECN-Markierung.

`TcpLink` stellt zuverlässige Datenströme mit der Rahmenstruktur `[u16_be Länge | Nutzlast]` bereit, deklariert `LinkCaps::RELIABLE_STREAM` und unterstützt den rahmenbasierten Datenaustausch über einen 2-Byte-Reservkopf und Zero-Copy-`BytesMut`-Pufferanpassung (zusätzlich steht `recv_frame_bytes_mut` zur Verfügung, um `BytesMut`-Rahmen direkt und kontrolliert auszuschneiden). `connect` führt den Verbindungsaufbau durch, `connect_reuse` und `sim_open_reuse` unterstützen das TCP Simultaneous Open, `TcpListener::bind` und `accept` nehmen eingehende Verbindungen an. `TcpError` und `TcpResult` bündeln die Fehlermeldungen.

### `HioMpConn` und `HioMpListener`

`HioMpConn` ist ein Verbindungs-Handle für eine einzelne Sitzung; der zugrunde liegende Reactor läuft fort, bis die Verbindung geschlossen wird:

- `connect(link_li, peer_addr_li, cfg)`: Client-Initiierung; Pfade werden als `(link, peer_addr)`-Paare aufgebaut.
- `listen(link_li, cfg)`: Der Server erstellt eine Sitzung auf einem bereits gebundenen Link.
- `from_punched(role, path_li, cfg)`: Verwendet direkt den durch Punching erhaltenen `PunchedPath` und stellt eine 1:1-Zuordnung zwischen lokalen und Remote-Pfaden sicher.
- `handle()`: Liefert ein `&MpShardHandle` für Worker über Kerne hinweg.
- `local_addr_li()`: Die Bindungsadresse des zugrunde liegenden Links.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: Hinzufügen von Pfaden in eine laufende Sitzung.
- `path_delivered_li()` / `path_rx_byte_li()`: Kumulierte ackte / RX-Bytes pro Pfad.
- `telemetry()`: Ein nicht-haltender Telemetrie-Lese-Handle.
- `into_handle()`: Konsumiert das Handle und übergibt `MpShardHandle` für den Threadübergang.

`HioMpListener::plan(addr, port_cnt, cfg)` dokumentiert lediglich den Bindeplan; bei `accept` werden die Ports in der hio-Laufzeitumgebung gebunden und ein serverseitiges `HioMpConn<HioUdpLink>` zurückgegeben; `plan_addr_li` ermöglicht die Wiederverwendung einer angegebenen Adresse.

### Gemeinsames Sitzungshandle `MpSessionHandle`

Sowohl `HioMpConn` als auch `MuxSessionHandle` wiederverwenden `MpSessionHandle` über `Deref`; Stream-, Datagramm-, Handschake- und Statistik-Methoden werden nur einmal implementiert:

- `open_stream` / `send` / `recv`: Zuverlässige Streams.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: Unzuverlässige Datagramme.
- `close`: Sanftes Schließen.
- `wait_established` / `is_established`: Auf den Abschluss des Handschake warten oder diesen abfragen.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: Statistiken und Pfad-Snapsshots.
- `handle()`: Liefert ein `MpShardHandle`.

### `MpShardHandle`

Ein begrenztes Handle zwischen Cross-Worker-Koroutinen und dem Reactor, das `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, Datagramm-Sende/-Empfang und `close` unterstützt. Es verhindert, dass der `Rc<RefCell<_>>`-Sitzungszustand aus dem Reactor-Thread herausgetragen wird.

### `HioMpMux` und `MuxSessionHandle`

`HioMpMux` wiederverwendet einen geteilten UDP-Port und einen TCP-Listen-Port nach obfuskierten Sitzungs-IDs:

- `new(udp_li, tcp_listener_li)`: Startet einen Single-Thread-Multiplexer.
- `register(key, cfg)`: Registriert eine Sitzung mit einem `ObfsKey` und gibt ein `MuxSessionHandle` zurück.
- `attach_udp_link` / `attach_tcp_link`: Hängt Roaming- oder Fallback-Transporter an eine bestehende Sitzung an.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: Verwaltungsabfragen.
- `send_punch`: Sendet obfuskierte Punching-Probedatenpakete über den geteilten UDP-Socket.
- `dial_mux_tcp`: Initiiert die Verbindung zum geteilten TCP-Listen-Port der Gegenstelle und schließt die Authentifizierung ab.

`MuxSessionHandle` ist ein registriertes Einzel-Sitzungshandle innerhalb von `HioMpMux`:

- `session_id()`: Die registrierte Sitzungsnummer.
- `path_cnt()`: Die Anzahl der über den Multiplexer registrierten aktuellen Pfade.
- Die übrigen Stream-, Datagramm-, Handschake- und Statistik-Methoden werden über `Deref` aus `MpSessionHandle` übernommen.

`mux_driver_cfg`, `mux_runtime_builder` und `tcp_rx_cap` liefern die serverseitigen Empfehlungs-Konfigurationen.

### Punch-Host

`HioPunchHost` implementiert den `PunchHost` aus [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) und stellt UDP-Binding, Port-Pools, gleichzeitiges TCP-Öffnen sowie Sleep- und Clock-Funktionen bereit, damit Punching-Strategien direkt auf echten Sockets laufen können.

`ObfsPunchHost::new(key, dir_client)` kapselt zusätzlich eine Schicht aus [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) darüber, sodass alle Punching-Strategien transparent auf obfuskierten Links funktionieren; `new_aead256` verwendet einen richtungsbezogenen AES-256-GCM-Schlüssel.

### Verwandte Crates

- [hio](https://atomgit.com/net3/hio): Die zugrunde liegende completion-basierte asynchrone Laufzeitumgebung und Socket-Schicht.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): Der Mehrpfad-Protokoll-Endautomat.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Link-Abstraktion und Puffer-Trait.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): Obfuskation und AEAD-Kapselung.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): Punching-Strategien und -Koordination.

## Leistungstest-Details

${ ./bench/detail.md }
