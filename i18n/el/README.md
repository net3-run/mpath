# Αρχιτεκτονική Μεταφοράς Πολλαπλών Διαδρομών και Πολλαπλών Φορέων

Το `mpath` είναι ανεξάρτητο σετ πρωτοκόλλων μεταφοράς πολλαπλών διαδρομών, σχεδιασμένο για cross-platform κόμβους υψηλού latency, υψηλού packet loss και ασθενών υπολογιστικών ικανοτήτων, που χρησιμοποιεί το `hio` για ενιαίο completion-based/readiness-based ασύγχρονο οδηγό και zero-copy buffer pool, αποκομίζοντας control plane establishment, NAT punch-through, multi-carrier TX/RX και per-stream congestion control σε plug-in οικογένεια crates.

## Ορίματα Μονάδων και Τοπολογία Εξαρτήσεων

```mermaid
flowchart TD
  App["Υπερανώτερη εφαρμογή ή εικονικό δίκτυο"] --> Boot["mpath-boot (dual-stack 4-καναλιά punch-through, STUN, TCP simultaneous open και bootstrap επαναχρησιμοποίησης)"]
  Msync["msync (multi-path incremental sync engine και CLI)"] --> Boot
  Bbb["bbb (cross-platform multi-path weak-network terminal, τοπική πρόβλεψη και ανεπαίσθητη επανασύνδεση)"] --> Boot
  Bbb --> BbbTerm["bbb-term (καθαρή state machine VT parsing, diff synchronization και τοπική πρόβλεψη)"]
  Boot --> Hio["mpath-hio (hio zero-copy runtime, UDP/TCP φορείς και στρώμα συναρμολόγησης)"]
  Boot --> Obfs["mpath-obfs (stream obfuscation με ihash και O(1) session demultiplexing)"]
  Boot --> Punch["mpath-punch (dual-stack punch-through στρατηγική, DualStackProfile και coordinator)"]
  Boot --> PubIp["mpath-pubip (dual-stack public internet probing, BT IPv6 DHT και network listening)"]
  Boot --> Ssh["mpath-ssh (native hio SSHv2 control channel)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (multi-source DoH resolution και anti-poisoning filtering)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O multi-path state machine)"]
  Hio --> Ctl["mpath-ctl (control bootstrap και unified signaling)"]
  Hio --> Punch
  Hio --> Link["mpath-link (link address και AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion και multi-strategy static enum)"]

  Sim["mpath-sim (publish=false discrete network simulation και reusable relay)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Συντονισμός Στρώματος Ελέγχου και Ροή Punch-Through

Το `mpath-ctl` εξαρτάται μόνο από `mpath-codec` και `thiserror`, χωρίς coupling με NAT classification, punch-through strategy ή data plane. Κάθε τύπος signaling μέσω unified message envelope `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` απομονώνει τον routing space:

- `0x0000..=0x00FF`: session initialization και multi-path metadata negotiation
- `0x0100..=0x01FF`: punch-through capability profile exchange και dual-end anti-collision coordination
- `0x0200..=0x02FF`：Συντονισμένη σήμανση πολλαπλών θυρών UDP για διάτρηση Cone NAT
- `0x0300..=0x03FF`: symmetric NAT port prediction και sweep punch-through signaling
- `0x0400..=0x04FF`：Συντονισμένη σήμανση ταυτόχρονης ενεργοποίησης TCP
- `0x8000..=0xFFFF`：Προσαρμόσιμες επεκτάσεις ελέγχου για υπηρεσίες ανώτερου επιπέδου

```mermaid
sequenceDiagram
  participant A as Κόμβος A (mpath-hio / simulation)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Κόμβος B

  A->>Ctl: Σύσταση control channel (SSH stdio / relay / direct)
  Ctl-->>B: Δημιουργία bidirectional reliable control channel
  Note over A,B: Fallback διαδρομή έτοιμη, session μέσω RelayLink με zero-wait

  par Στάδιο 1: Profile exchange και role arbitration (0x0100)
    A->>B: PunchProfile (NatType, candidate addresses, local_nonce)
    B->>A: PunchProfile (NatType, candidate addresses, remote_nonce)
  end
  Note over A,B: Όταν και οι δύο εκκινούν punch-through ταυτόχρονα, stateless breaking of anti-collision deadlock via local_nonce > remote_nonce

  alt Συντρέχουν οι προϋποθέσεις άμεσης σύνδεσης
    Note over A,B: Επιλογή στρατηγικής βάσει πίνακα NAT 9x9 (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: Συντονισμένη χρονισμένη σήμανση PunchStrategy::initiate
    B-->>A: PunchStrategy::respond response και binding τοπικού socket
    A<-->B: Concurrent probing same handle και PunchPacket validation
    Note over A,B: Μετάβαση με μηδενικό fd· παράδοση του Vec<PunchedPath> στην πολυδιαδρομική συσσώρευση mpath-core
  else Symmetric wall blocking ή path timeout backoff
    Note over A,B: Entry into backoff και blacklist protection, retention of RelayLink fallback path
  end
```

## Ασύγχρονο και Zero-copy Σχεδιασμός

- Completion-based ownership transfer: `AsyncLink<B: OwnedBuf>` μέσω `send_to(dst, buf)` και `recv_from(buf)` επιστρέφει buffer ownership στην ίδια διαδρομή, συνδυασμένο με `SlabPage` και `LocalSlabPool` για steady-state zero heap allocation, auto-enable `UDP_SEGMENT` batch σε Linux, seamless λειτουργία σε Windows και macOS.
- Control plane / data plane decoupling: `ControlBootstrap` και `ControlChannel` επαναχρησιμοποιούνται μόνο για initial signaling establishment και uncoupled message dispatch, προσαρμοσμένο για SSH stdio, relay, custom transport ή direct bootstrap.
- Symmetric pluggable punch-through: `PunchStrategy<B, H>` unified encapsulation of active-side `initiate` και passive-side `respond`, Cone, Sym (με EasyTier 84/25 socket array και full-cycle LCG port spray) και TCP simultaneous open strategies all merged into `mpath-punch`; `DualStackProfile` concurrent competition across 4 independent channels: public IPv4, public IPv6, overlay/LAN IPv4 (Tailscale / LAN) και overlay IPv6, first hit establishes session, remaining channels hot-aggregated online via `HioMpPathAdder`; path MTU uses IPv4 `1340->1472 B` και IPv6/overlay `1200->1452 B` family-differentiated probing, combined with `dont_frag_ok` protection, `EMSGSIZE` zero-RTT upper-bound narrowing και mixed-flow blackhole detection on-demand downshift re-probing.
- Non-blocking async multi-path και per-stream congestion scheduling: Each blocking path drained asynchronously by independent TX task, eliminating slow-path head-of-line blocking; `StreamClass` assigns `Highspeed` (latency gradient και random loss decoupling, trTCM rate-limit adaptive unlock re-probing) to high-throughput και VOD streams, `Smooth` to background sync streams, combined with ECF/BLEST heterogeneous RTT scheduling to avoid public-internet και low-latency tunnel mixed running triggering reordering blocking; TCP sub-paths declaring `RELIABLE_STREAM` skip packet-level retransmission και secondary congestion control.

## Επιλογή Network Simulation και Ενσωματωμένο Framework

Σύγκριση συνηθισμένων network simulation solutions σε Rust:

| Solution                 | Mechanism                                                                 | Target Layer                                            | Compatibility with `hio` και transport state machine                                                                                                     |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Deterministic virtual clock και composable queues                         | UDP / QUIC protocol stack                               | Closest approach, αλλά not natively adapted to `AsyncLink<OwnedBuf>` και multi-path NAT matrix                                                           |
| `turmoil`                | Intercepts `tokio::net` injecting latency και loss                        | Tokio distributed services                              | Bound to `tokio`, not applicable to sans-I/O και `hio`                                                                                                   |
| `madsim`                 | Replaces Tokio runtime και hijacks clock και random source                | Tokio cluster deterministic testing                     | Strongly bound to `tokio`, introduces heavy runtime coupling                                                                                             |
| `Linkem`                 | Linux `netns` και kernel `netem` virtual NIC                              | Linux real binary black-box stress testing              | Requires Linux root, cannot reproduce at millisecond level locally on macOS                                                                              |
| [mpath-sim](./mpath-sim) | Deterministic discrete-event clock, `LinkProfile` και 9-state virtual NAT | Protocol kernel, punch-through machine και `hio` driver | Zero external runtime dependencies, supports millisecond-level reproduction of WAN loss, ISP token-bucket rate limiting και NAT punch-through within 10s |

Η simulation package ορίζει `publish = false` στο `Cargo.toml`; τα issues εξυπηρετούνται προτεραιότητα offline reproduction και fixing στο [mpath-sim](./mpath-sim) πριν από multi-node public-internet field testing.

## Module List

Το workspace περιλαμβάνει 17 highly-cohesive packages, πλήρως ενεργοποιημένα zero `Arc` / `Mutex` / atomic variables και full `ihash` static gate:

### Βασικά Interfaces και Protocol Layer

- [mpath-codec](./mpath-codec): Binary codec, ορίζοντα `Reader`, `Writer`, `Encode` και `Decode`.
- [mpath-link](./mpath-link): Runtime-uncoupled link address και capability bit model, ορίζοντα zero-copy async `AsyncLink<B: OwnedBuf>`.
- [mpath-ctl](./mpath-ctl): Decoupled control plane establishment και signaling channel abstraction, ορίζοντα `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` και domain-partitioned `ControlMsg`.
- [mpath-doh](./mpath-doh): `hio`-based multi-source RFC 8484 DoH resolver, με built-in domestic/international bootstrap IP whitelist, hedging race-and-competition και poisoning filtering.
- [mpath-nat](./mpath-nat): 9-state `NatType` model, RFC 5389 STUN codec, `NatClassifier` και NAT-PMP (RFC 6886) / PCP (RFC 6887) stateless codec.
- [mpath-pubip](./mpath-pubip): Dual-stack public IPv4 / IPv6 probing, overlay (Tailscale/WireGuard) address track-separated extraction, BT IPv6 Mainline DHT (BEP 32 / BEP 42) και university mirror cold-start, cross-platform disconnect event listening και cross-core SPSC cache.
- [mpath-obfs](./mpath-obfs): Υποστηρίζει ultra-fast `ihash` obfuscation header (20 bytes) και single-pass hardware `AES-128/256-GCM` / `AEGIS-128L` AEAD (32 bytes), συνδυασμένο με `O(1)` session demultiplexing και `2048`-bit sliding-window replay protection.

### Congestion Control, Kernel, Punch-Through και Runtime Layer

- [mpath-cc](./mpath-cc): Multi-strategy static enum congestion control engine (`Congestion` promotes shared `CoreState`, καλύπτει `Highspeed`, `Smooth`, `Balanced`, `Fixed` strategies και hot-swapping).
- [mpath-core](./mpath-core): Pure sans-I/O multi-path ARQ state machine, provido independent packet-number space, `FlightRing` fixed-length ring in-flight tracking, sliding bitmap `RecvBitmap`, cross-path 64-bit `SNACK`, `ACK_FREQUENCY` downscaling, `SkipSeq` retirement, `RELIABLE_STREAM` bypass, micro-redundant tail-packet cloning και `on_datagram_bytes` zero-copy receive path.
- [mpath-punch](./mpath-punch): Dual-stack concurrent punch-through coordination και multi-strategy implementation, με built-in `DualStackProfile`, `PunchCoordinator` και Cone UDP (`0x0200`), symmetric NAT prediction sweep (`0x0300`), TCP simultaneous open (`0x0400`) strategies.
- [mpath-hio](./mpath-hio): `hio`-based single-core zero-copy async runtime και transport carrier, provido `SlabPage`, `LocalSlabPool`, batch TX/RX και `UDP_SEGMENT` / `ECN_ECT0` offloading, 4-level bitmap `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` dynamic hot-add path και dead-path slot reclamation και `MpShardHandle`.
- [mpath-boot](./mpath-boot): Reusable dual-stack 4-channel punch-through, UDP racing, TCP simultaneous open, hot-aggregation και roaming bootstrap layer, για direct integration από `msync`, `bbb` και άλλα upper-layer tools.
- [mpath-ssh](./mpath-ssh): `hio`-native async SSHv2 control plane channel, ικανό να μεταφέρει `ControlMsg` μέσω standard streams χωρίς να δημιουργεί external `ssh` processes.

### Application Terminal, Sync Engine και Simulation Package

- [bbb-term](./bbb-term): Runtime-dependency-free terminal state machine (VT parser, Screen grid diff computation, ANSI incremental rendering και local speculative echo engine).
- [bbb](./bbb): Cross-platform multi-path weak-network interactive terminal και single-line command execution tool, συνδυάζει `mpath-boot` full-channel punch-through, `bbb-term` predictive echo και seamless auto-reconnect.
- [msync](./msync): FastCDC chunking-based, range-digest comparison, zero-RTT incremental direct-push, `Rc<[ChunkMeta]>` και per-core SPSC `ComputePool`, adaptive `zstd` passthrough, SSH control bootstrap, OS-randomized fixed multi-port pool και decoupled UDP/TCP concurrent multi-path high-speed incremental sync engine.
- [mpath-sim](./mpath-sim)：Ντετερμινιστική προσομοίωση δικτύου διακριτών συμβάντων, περιορισμός ρυθμού με κουβά διακριτών συμβάντων ISP, επαναχρησιμοποίηση `ChannelData` μέσω `RelayLink`, εικονικό NAT 9 καταστάσεων, έγχυση σφαλμάτων από άκρο σε άκρο και πακέτα δοκιμής διάτρησης NAT (`publish = false`).
