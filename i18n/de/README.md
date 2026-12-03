# Multipath-Multicarrier-Transferarchitektur

`mpath` ist ein unabhängiger Multipath-Transferprotokoll-Stack für hochlatente, packet-loss-intensive und rechenleistungsschwache cross-Plattform-Knoten. Er nutzt `hio` für ein einheitliches asynchrones Vervollständigungs-/Bereitstellungsmodell und einen Zero-Kopie-Pufferpool und entkoppelt die Kontroll-Ebenen-Einrichtung, NAT-Punching, Multipath-Multicarrier-Übertragung sowie pro-Fluss-Kongestionskontrolle in eine Plug-in-fähige Crate-Familie.

## Modulgrenzen und Abhängigkeitstopologie

```mermaid
flowchart TD
  App["Oberanwendung oder virtuelles Netzwerk"] --> Boot["mpath-boot (Dual-Stack 4-Kanal-Punching, STUN, TCP Simultaneous Open und Reuse-Bootstrap)"]
  Msync["msync (Multipath-Inkremental-Sync-Engine und CLI)"] --> Boot
  Bbb["bbb (cross-Plattform-Multipath-Weak-Network-Terminal, lokale Vorhersage und unsichtbares Reconnect)"] --> Boot
  Bbb --> BbbTerm["bbb-term (reine Zustandsmaschine VT-Parsing, Delta-Sync und lokale Vorhersage)"]
  Boot --> Hio["mpath-hio (hio Zero-Kopie-Runtime, UDP/TCP-Transportmedien und Assemblage-Ebene)"]
  Boot --> Obfs["mpath-obfs (ihash-basierte Stream-Verdunkelung und O(1)-Session-Demultiplexing)"]
  Boot --> Punch["mpath-punch (Dual-Stack-Punching-Strategien, DualStackProfile und Koordinator)"]
  Boot --> PubIp["mpath-pubip (Dual-Stack-Öffentliches-Netz-Erkundung, BT IPv6 DHT und Netzwerkausleuchtung)"]
  Boot --> Ssh["mpath-ssh (natives hio SSHv2-Kontrollkanal)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (Multisource-DoH-Nameauflösung und Anti-Poisoning-Filterung)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O Multipath-Zustandsmaschine)"]
  Hio --> Ctl["mpath-ctl (Kontroll-Bootstrap und einheitliche Signalisierung)"]
  Hio --> Punch
  Hio --> Link["mpath-link (Link-Adressen und AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion und Multi-Strategy-Statik-Enum)"]

  Sim["mpath-sim (publish=false diskrete Netzwerksimulation und Reuse-Relay)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Steuerungsebenen-Abstimmung und Punching-Verfahren

`mpath-ctl` hängt ausschließlich von `mpath-codec` und `thiserror` ab und ist nicht an NAT-Klassifikation, Punching-Strategien oder die Datenebene gekoppelt. Verschiedene Signalisierungen werden über den einheitlichen Nachrichtenumhüllungs-Wrapper `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` in isolierten Adressräumen geroutet:

- `0x0000..=0x00FF`: Session-Initialisierung und Multipath-Metainfo-Verhandlung
- `0x0100..=0x01FF`: Punching-Fähigkeitsprofil-Austausch und Kollisionsvermeidung auf beiden Enden
- `0x0200..=0x02FF`: Cone UDP Multi-Port-kooperatives Punching-Signalisierung
- `0x0300..=0x03FF`: Symmetrische NAT-Portvorhersage und Frequency-Sweep-Punching-Signalisierung
- `0x0400..=0x04FF`: TCP Simultaneous Open Koordinierungs-Signalisierung
- `0x8000..=0xFFFF`: Oberanwendungs-eigene Steuerungs-Extension

```mermaid
sequenceDiagram
  participant A as Knoten A (mpath-hio / Simulation)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Knoten B

  A->>Ctl: Kontrollkanal aufbauen (SSH stdio / Relay / Direktverbindung)
  Ctl-->>B: Bidirektionale zuverlässige Kontrollkanal etablieren
  Note over A,B: Fallback-Pfad bereit, Session über RelayLink ohne Wartezeit aufbauen

  par Phase 1: Profilaustausch und Rollenentscheidung (0x0100)
    A->>B: PunchProfile (NatType, Kandidat-Adressen, local_nonce)
    B->>A: PunchProfile (NatType, Kandidat-Adressen, remote_nonce)
  end
  Note over A,B: Bei gleichzeitigem Punching beider Enden wird das Kollisionsstalemate stateless durch local_nonce > remote_nonce aufgelöst

  alt Direktverbindungsvoraussetzungen erfüllt
    Note over A,B: Strategieauswahl gemäß 9x9-NAT-Matrix (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate koordinierte Timing-Signalisierung
    B-->>A: PunchStrategy::respond antwortet und bindet lokalen Socket
    A<-->B: Gleichzeitige Sonde am selben Handle und PunchPacket-Validierung
    Note over A,B: Null-fd-Übergabe von Vec<PunchedPath> an mpath-core Multipath-Aggregation
  else Symmetrische Wall-Blockade oder Pfad-Timeout-Backoff
    Note over A,B: Backoff- und Blacklist-Schutz aktivieren, RelayLink-Fallback-Pfad beibehalten
  end
```

## Asynchrones und Zero-Kopie-Design

- Vervollständigungsbasierte Ownership-Übertragung: `AsyncLink<B: OwnedBuf>` gibt die Puffer-Ownership über `send_to(dst, buf)` und `recv_from(buf)` auf demselben Weg zurück. Zusammen mit `SlabPage` und `LocalSlabPool` wird im stabilen Zustand eine Null-Heap-Allokierung erreicht. Auf Linux wird `UDP_SEGMENT`-Batching automatisch aktiviert; auf Windows und macOS läuft der Betrieb nahtlos.
- Entkopplung von Kontroll- und Datenebene: `ControlBootstrap` und `ControlChannel` sind ausschließlich für die initiale Signalisierungs-Einrichtung und die entkoppelte Nachrichtendissemination zuständig. Sie unterstützen SSH stdio, Relay, benutzerdefinierte Transporte oder Direktverbindung-Bootstrap.
- Symmetrisches Plug-in-fähiges Punching: `PunchStrategy<B, H>` kapselt einheitlich die aktive Seite `initiate` und die passive Seite `respond`. Cone, Sym (inkl. EasyTier 84/25-Socket-Array und Full-Period-LCG-Port-Spraying) und TCP Simultaneous Open-Strategien sind alle in `mpath-punch` integriert. `DualStackProfile` konkurriert parallel über vier unabhängige Kanäle: öffentliches IPv4, öffentliches IPv6, Overlay/LAN-IPv4 (Tailscale / LAN) und Overlay-IPv6. Der erste Treffer etabliert die Session; die übrigen Kanäle werden online per `HioMpPathAdder` dynamisch aggregiert. Die Pfad-MTU-Erkundung unterscheidet die IPv4-Familie `1340->1472 B` von der IPv6/Overlay-Familie `1200->1452 B`, kombiniert mit `dont_frag_ok`-Schutz, `EMSGSIZE`-Zero-RTT-Obergrenzen-Einengung und gemischtem Stream-Blackhole-Erkennung zur bedarfsgesteuerten Downgrade-Re-Erkundung.
- Asynchrones blockfreies Multipath- und pro-Fluss-Kongestionsscheduling: Jeder blockierende Pfad wird von einem eigenständigen TX-Task asynchron geleert, was Head-of-Line-Blockade langsamer Pfade eliminiert. `StreamClass` weist Hochdurchputz- und VoD-Streams `Highspeed` zu (Latenzgradient und zufälliger Paketverlust entkoppelt, trTCM-Limit-Adaptive-Unlock-Re-Erkundung) und Hintergrund-Sync-Streams `Smooth`, kombiniert mit ECF/BLEST-heterogenem RTT-Scheduling, um Reordering-Blockade bei Mischbetrieb von öffentlichem Netz und Low-Latency-Tunneln zu vermeiden. TCP-Unterpfade mit deklarierter `RELIABLE_STREAM` überspringen Paket-Level-Neuübertragung und sekundäre Kongestionskontrolle.

## Netzwerksimulationsauswahl und eingebettetes Framework

Vergleich gängiger Rust-Netzwerk-Simulationsschemata:

| Verfahren                | Funktionsmechanismus                                                              | Anwendbare Ebene                                   | Kompatibilität mit `hio` und Transfer-Zustandsmaschine                                                                                                            |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Deterministische virtuelle Uhr und komposable Queues                              | UDP / QUIC Protokollstack                          | Am nächsten an der Idee, adaptiert aber nicht nativ `AsyncLink<OwnedBuf>` und Multipath-NAT-Matrix                                                                |
| `turmoil`                | `tokio::net` abgreifen, Latenz und Packet Loss einspritzen                        | Tokio Distributed Services                         | An `tokio` gebunden, nicht für sans-I/O und `hio` geeignet                                                                                                        |
| `madsim`                 | Tokio-Runtime ersetzen, Uhr und Zufallsquelle übernehmen                          | Tokio-Cluster-Deterministik-Tests                  | Stark an `tokio` gebunden, führt schwere Runtime-Kopplung ein                                                                                                     |
| `Linkem`                 | Linux `netns` und Kernel-`netem` virtuelle NIC                                    | Linux echte Binär-Blackbox-Lasttests               | Hängt von Linux root-Privilegien ab, keine lokale Millisekunden-Reproduktion auf macOS möglich                                                                    |
| [mpath-sim](./mpath-sim) | Deterministische diskrete Ereignis-Uhr, `LinkProfile` und 9-Zustand-virtuelle NAT | Protokollkern, Punching-Maschine und `hio`-Treiber | Null externe Runtime-Abhängigkeiten, unterstützt Millisekunden-Reproduktion von WAN-Packet-Loss, ISP Token-Bucket-Limitierung und NAT-Punching innerhalb von 10 s |

Das Simulationspaket wird in `Cargo.toml` mit `publish = false` konfiguriert. Probleme werden vorrangig offline in [mpath-sim](./mpath-sim) reproduziert und behoben, bevor Multi-Host-Öffentliches-Netz-Tests durchgeführt werden.

## Modulübersicht

Der Workspace umfasst 17 hochkohäsive Pakete, mit vollständig aktiviertem Null-`Arc` / `Mutex` / atomare-Variablen-Verbot und durchgängigem `ihash`-Statischem-Gate:

### Grundlegende Schnittstellen und Protokollebene

- [mpath-codec](./mpath-codec): Binärer Codec, definiert `Reader`, `Writer`, `Encode` und `Decode`.
- [mpath-link](./mpath-link): Laufzeit-unabhängiges Link-Adress- und Feature-Bit-Modell, definiert Zero-Kopie-asynchrones `AsyncLink<B: OwnedBuf>`.
- [mpath-ctl](./mpath-ctl): Entkoppelte Kontroll-Ebenen-Einrichtung und Signalisierungs-Kanalabstraktion, definiert `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` und domänenbasiertes `ControlMsg`.
- [mpath-doh](./mpath-doh): `hio`-basierter Multisource-RFC-8484-DoH-Auflöser, mit eingebauter In-/Out-Bootstrap-IP-Whitelist, Hedge-Racing und Anti-Poisoning-Filterung.
- [mpath-nat](./mpath-nat): 9-Zustand-`NatType`-Modell, RFC-5389-STUN-Codec, `NatClassifier` und stateless NAT-PMP (RFC 6886) / PCP (RFC 6887)-Codec.
- [mpath-pubip](./mpath-pubip): Dual-Stack-Öffentliches-Netz-IPv4/IPv6-Erkundung, Overlay-(Tailscale/WireGuard)-Adress-Spur-Extraktion, BT IPv6 Mainline DHT (BEP 32 / BEP 42) und University-Mirror-Kaltstart, cross-Plattform-Disconnect-Ereignis-Überwachung und Cross-Core-SPSC-Cache.
- [mpath-obfs](./mpath-obfs): Unterstützt ultraschnellen `ihash`-Obfuscations-Header (20 Byte) und Single-Pass-Hardware-`AES-128/256-GCM` / `AEGIS-128L`-AEAD (32 Byte), kombiniert mit `O(1)`-Session-Demultiplexing und `2048`-Bit-Sliding-Window-Anti-Replay-Schutz.

### Kongestionskontrolle, Kern, Punching und Runtime-Ebene

- [mpath-cc](./mpath-cc): Multi-Strategy-Static-Enum-Kongestionskontroll-Engine (`Congestion` hebt gemeinsamen `CoreState` an, umfasst `Highspeed`, `Smooth`, `Balanced`, `Fixed`-Strategien sowie Hot-Switching).
- [mpath-core](./mpath-core): Reiner sans-I/O-Multipath-ARQ-Zustandsautomat, liefert eigenständige Paketnummernräume, `FlightRing`-Fixed-Length-Flighting-Tracking, Slide-Bitmap-`RecvBitmap`, Cross-Path-64-bit-`SNACK`, `ACK_FREQUENCY`-Downmodulation, `SkipSeq`-Abschreibung, `RELIABLE_STREAM`-Bypass, Mikroredundanz-Tail-Paket-Klon und `on_datagram_bytes`-Zero-Kopie-Empfangspfad.
- [mpath-punch](./mpath-punch): Dual-Stack-Parallel-Punching-Koordination und Multi-Strategy-Implementierung, mit eingebautem `DualStackProfile`, `PunchCoordinator` sowie Cone-UDP-(`0x0200`), Symmetrische-NAT-Vorhersage-Frequency-Sweep-(`0x0300`) und TCP-Simultaneous-Open-(`0x0400`)-Strategien.
- [mpath-hio](./mpath-hio): `hio`-basierter Single-Core-Zero-Kopie-asynchroner Runtime und Transportmedium, liefert `SlabPage`, `LocalSlabPool`, Batch-Send/Receive und `UDP_SEGMENT` / `ECN_ECT0`-Offload, 4-Stufen-Bitmap-`MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder`-dynamisches Hot-Add-Pfad sowie Dead-Path-Slot-Wiederverwendung und `MpShardHandle`.
- [mpath-boot](./mpath-boot): Wiederverwendbare Dual-Stack-4-Kanal-Punching-, UDP-Racing-, TCP-Simultaneous-Open-, Hot-Aggregation- und Roaming-Bootstrap-Ebene, für direkte Anbindung von Oberanwendungs-Tools wie `msync` und `bbb`.
- [mpath-ssh](./mpath-ssh): `hio`-nativ implementierter asynchroner SSHv2-Kontrollkanal, transportiert `ControlMsg` über Standardströme ohne Ableitung externer `ssh`-Prozesse.

### Anwendungsterminal, Synchronisations-Engine und Simulationspaket

- [bbb-term](./bbb-term): Laufzeit-unabhängige Terminal-Zustandsmaschine (VT-Parser, Screen-Grid-Delta-Berechnung, ANSI-Inkremental-Rendering und lokale Spekulations-Echo-Engine).
- [bbb](./bbb): Cross-Plattform-Multipath-Weak-Network-interaktives Terminal und Single-Line-Befehlsausführungstool, kombiniert `mpath-boot`-Full-Channel-Punching, `bbb-term`-Vorhersage-Echo und nahtlose automatische Reconnection.
- [msync](./msync): FastCDC-basierte Chunking, Bereichs-Zusammenfassungsvergleich, Zero-RTT-Inkremental-Direkt-Push, `Rc<[ChunkMeta]>` und Per-Core-SPSC-`ComputePool`, adaptives `zstd`-Passthrough, SSH-Kontroll-Bootstrap, OS-zufällige Fix-Multi-Port-Pool und entkoppelte UDP/TCP-Parallelität – Multipath-Hochgeschwindigkeits-Inkremental-Sync-Engine.
- [mpath-sim](./mpath-sim): Deterministische diskrete Ereignis-Netzwerksimulation, ISP-Token-Bucket-Limitierung, `ChannelData`-Reuse-Relay-`RelayLink`, 9-Zustand-virtuelle NAT sowie End-to-End-Fehlereinjection und NAT-Punching-Testpaket (`publish = false`).
