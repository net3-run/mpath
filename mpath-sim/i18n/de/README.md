# Deterministisches Netzwerk- und NAT-Simulator

`mpath-sim` lässt Multipath-Protokolle rein im Speicher ablaufen: Ein virtueller Uhrzeiger treibt diskrete Ereignisse voran, ein 9-Zustands-NAT-Gateway entscheidet über Mappings und Filterung, und Verbindungen wenden gemäß Konfiguration Verzögerungen, Paketverluste sowie Drosselungen an. Mit demselben Code lassen sich Minuten dauernde WAN-Szenarien innerhalb von Millisekunden ausführen – und die Ergebnisse sind reproduzierbar.

Das Framework ist weder an reale Netzwerkinterfaces gebunden noch von asynchronen Laufzeitumgebungen abhängig. Über `SimWorld` werden Knoten, Sockets, Verbindungen sowie ein Punching-Host bereitgestellt, sodass Unit- und Regressionstests diese direkt ansteuern können.

## Verwendung und Schnittstellen

```rust
//! Zeigt, wie in einem deterministischen virtuellen Netzwerk ein Handshake abgeschlossen und ein Stream übertragen wird.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Ein fester Seed macht Paketverluste, Jitter und Zeitabläufe vollständig reproduzierbar
  let world = SimWorld::new(0x2026_1201);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(40),
    ..Default::default()
  };
  let cli_node = world.add_node(NatType::FullCone, Ipv4Addr::new(198, 51, 100, 1), profile);
  let srv_node = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 2),
    profile,
  );

  // Einen virtuellen Socket binden und die öffentliche Adresse des Servers abrufen
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Die virtuelle Zeit jeweils um 2 ms vorantreiben, bis beide Seiten den Handshake abgeschlossen haben
  let step = Duration::from_millis(2);
  while !cli.is_active() || !srv.is_active() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("handshake timeout").into());
    }
  }

  // Einen Stream senden, ihn auf der Gegenseite lesen und schließlich mit FIN beenden
  let stream = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(stream, Bytes::from_static(b"hello mpath-sim"))?;
  cli.finish_stream(stream)?;

  let mut got = Vec::new();
  while got.is_empty() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    while let Some(chunk) = srv.poll_chunk() {
      got.extend_from_slice(&chunk.data);
    }
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("transfer timeout").into());
    }
  }
  println!("Virtuelle Zeit {:?} – {} Byte empfangen", world.elapsed(), got.len());
  Ok(())
}
```

Den vollständigen Code finden Sie unter [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` erstellt einen klonbaren Welt-Handle; bei identischem Seed und identischer Operationssequenz ergeben sich stets dieselben Ergebnisse.

- `add_node` / `add_node_with_nat`: Fügt einen Knoten bzw. einen Knoten mit NAT-Verhalten hinzu und gibt dessen Knoten-ID zurück.
- `bind_socket` / `bind_socket_with_mtu`: Bindet einen virtuellen UDP- oder TCP-Socket an einen Knoten.
- `node_pub_addr`: Gibt die öffentliche Adresse eines Knotens nach NAT-Mapping ab.
- `set_node_profile` / `set_socket_profile`: Ersetzt die Parameter einer Verbindung.
- `set_blackout` / `set_socket_blackout`: Simuliert einen Verbindungsabbruch.
- `rebind_nat`: Wechselt die öffentliche IP-Adresse eines Knotens, um Roaming-Szenarien nachzubilden.
- `node_stat`: Liest die kumulierten Zählwerte für Senden, Empfangen, Paketverluste und ECN.
- `now` / `elapsed` / `advance_by` / `step`: Treibt die virtuelle Zeit voran.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: Paketerfassung sowie Header-Verläufe einzelner Pakete.

### `LinkProfile`

Beschreibt die physikalischen und betrieblichen Eigenschaften einer unidirektionalen Verbindung; die Standardwerte entsprechen einer sauberen Verbindung mit 20 ms Laufzeit:

- `prop_delay`, `jitter`: Ausbreitungsverzögerung und gleichmäßiger Jitter.
- `bw_bps`, `queue_byte_cap`: Engpassbandbreite und maximales Warteschlangenvolumen von DropTail.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: Ein- oder zweistufiger Token-Bucket-Policer, der Pakete verwerfen oder mit ECN markieren kann.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: Unabhängiger Paketverlust sowie Burst-Paketverluste nach dem Gilbert-Elliott-Modell.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: Paketumordnung sowie Verzögerungsspitzen mit Heavy-Tail-Verteilung.
- `ack_compress_span`: Bündelt kleine ACKs.
- `blackout`, `block_udp`, `mtu`: Verbindungsabbruch, ausschließliches Blockieren von UDP sowie ein Path-MTU-Blackhole.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel zur aktiven Warteschlangenverwaltung.
- `tcp_rto`: Wartezeit vor einer erneuten Übertragung bei verlorenen Segmenten eines zuverlässigen TCP-Transports.

`SimLinkStat` fasst für jede Richtung die gesendeten und empfangenen Bytes sowie Pakete zusammen. Zudem werden Ursachen für Paketverluste – Zufallsereignisse, Warteschlangen, Token-Buckets, NAT, MTU, CoDel, Blackholes – sowie ECN-Markierungen und TCP-Wiederholungsversuche erfasst.

### `SimNat`

`SimNat` ist ein Gateway mit echtem Zustand, das nach `NatType` routet: Bei konischen NATs verwaltet es endpunktunabhängige Mappings, bei symmetrischen NATs weist es Ports anhand von Quell-Ziel-Tupeln zu. Zudem implementiert es endpunktunabhängige, adressbezogene bzw. portbezogene eingehende Filter. `with_port_range` kann den Bereich der zugewiesenen Ports verengen oder erweitern, um hart symmetrische Szenarien zu erzeugen.

### Sitzungen steuern

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)` treibt Senden, Empfangen und Timer eines Sitzungspaares voran.
- `drive_flow_li(world, flow_li, step)` treibt mehrere `SimFlow`-Instanzen gleichzeitig voran, die sich denselben Engpassknoten teilen.
- `run_pair(world, future_a, future_b, max_sim_dur)` führt zwei Futures in der virtuellen Zeit parallel ab, was sich für asynchrone Abläufe wie Punching eignet.

### Punching und Relaying

`world.host(node_id)` gibt einen `SimPunchHost` zurück, der `mpath_punch::PunchHost` implementiert und es ermöglicht, echte Punching-Strategien auf simulierten Knoten auszuführen. `SimControlPair::new(world, ep_a, ep_b, one_way)` erzeugt ein Paar Kontrollkanäle mit Laufzeitverzögerung, das sowohl `ControlChannel` als auch `PunchSignal` implementiert.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` fügt jeder beliebigen Verbindung einen 4-Byte-`ChannelData`-Header hinzu und nutzt Kanäle zur Multiplexung des Relay-Traffics. `RelayQueue::push_drop_oldest` und `PushOutcome` stellen eine begrenzte Warteschlange sowie eine Strategie zum Verwerfen ältester Pakete bereit; `ChannelDataHdr` übernimmt die Kodierung und Dekodierung der Header.

### Paketerfassung und Verläufe

`PcapWriter` kann Ausgaben im libpcap-Format erzeugen, sodass sie sich mit Wireshark untersuchen lassen. `SimPacketTrace` zeichnet für jedes gesendete Paket den Knoten, den Pakettyp, die Sequenznummer und die Länge auf, um Overhead und FEC-Verhältnisse zu überprüfen.

### Verwandte Crates

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): Die zu testende sans-I/O-Sitzung.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Abstraktionen für Verbindungen und Puffer.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT-Typdefinitionen.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): Ausführung der Punching-Strategie auf einem simulierten Host.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): Implementierung derselben Sitzung auf einer echten Laufzeitumgebung.
