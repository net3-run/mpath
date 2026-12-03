# Muundo wa Usafirishaji wa Njia Nyingi na Vifaa Nyingi

`mpath` ni stack ya protokoli za usafirishaji wa njia nyingi iliyojitenga kwa node za cross-platform zenye latency ya juu, upotezaji wa packets nyingi na uwezo mdogo wa hesabu; inatumia `hio` kama muongozo wa async mmoja wa completion-based/readiness-based pamoja na buffer pool ya zero-copy, ikikata control-plane bootstrap, NAT hole-punching, upokeaji na utoaji wa vifaa nyingi na congestion control kwa stream kama familia ya crate zinazohamishika.

## Mipaka ya Module na Topolojia ya Kitegemeo

```mermaid
flowchart TD
  App["Programu ya kiwango cha juu au Mtandao wa Virtual"] --> Boot["mpath-boot (dual-stack channel 4 hole-punching, STUN, TCP simultaneous open na bootstrap ya utoro)"]
  Msync["msync (engine ya sync ya incremental ya njia nyingi na CLI)"] --> Boot
  Bbb["bbb (terminal ya njia nyingi ya mtandao dhaifu cross-platform, uaguzi wa mahali na reconnect isiyoonekana)"] --> Boot
  Bbb --> BbbTerm["bbb-term (state machine safi ya VT parsing, sync ya tofauti na uaguzi wa mahali)"]
  Boot --> Hio["mpath-hio (hio runtime ya zero-copy, vifaa vya UDP/TCP na tabaka la kuboresha)"]
  Boot --> Obfs["mpath-obfs (obfuscation ya stream kulingana na ihash na demultiplexing ya session ya O(1))"]
  Boot --> Punch["mpath-punch (michoro ya hole-punching ya dual-stack, DualStackProfile na coordinator)"]
  Boot --> PubIp["mpath-pubip (utambuzi wa public IPv4/IPv6, BT IPv6 DHT na usikilizaji wa mtandao)"]
  Boot --> Ssh["mpath-ssh (channel ya control ya SSHv2 ya hio asili)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (DNS over HTTPS ya vyanzo vingi na filtration ya poison)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (state machine ya njia nyingi ya sans-I/O)"]
  Hio --> Ctl["mpath-ctl (bootstrap ya control na signaling iliyoandikishwa)"]
  Hio --> Punch
  Hio --> Link["mpath-link (anwani ya link na AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion na enum ya michoro nyingi ya static)"]

  Sim["mpath-sim (simulation ya mtandao ya discrete iliyopachikwa=false na relay ya kutorudisha)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Usawazana wa Tabaka la Udhibiti na Mchakato wa Hole-Punching

`mpath-ctl` inategemea `mpath-codec` na `thiserror` tu, isiyoingiliana na NAT classification, michoro ya hole-punching au data-plane. Aina zote za signaling zinapita envelope ya ujumbe iliyoandikishwa `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` ili kutenga nafasi ya routing:

- `0x0000..=0x00FF`: uanzishaji wa session na ushauriano wa metadata ya njia nyingi
- `0x0100..=0x01FF`: mabadiliko ya portrait ya uwezo wa hole-punching na usawazana wa kupinga collision pande zote mbili
- `0x0200..=0x02FF`: signaling ya hole-punching ya pamoja ya Cone UDP multi-port
- `0x0300..=0x03FF`: signaling ya uaguzi wa port ya NAT ya symmetric na hole-punching ya sweep-frequency
- `0x0400..=0x04FF`: signaling ya usawazana wa TCP simultaneous open
- `0x8000..=0xFFFF`: upanuzi ya udhibiti wa kumpangilia wa biashara ya kiwango cha juu

```mermaid
sequenceDiagram
  participant A as Node A (mpath-hio / simulation)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Node B

  A->>Ctl: Kuunda channel ya control (SSH stdio / relay / direct)
  Ctl-->>B: Kuunda channel ya control ya reliable ya mwelekeo mawili
  Note over A,B: Njia ya msingi tayari, inaweza kuanzisha session kwa RelayLink bila kutarajia

  par Awamu ya kwanza: Mabadiliko ya portrait na uamuzi wa jukumu (0x0100)
    A->>B: PunchProfile (NatType, anwani za candidates, local_nonce)
    B->>A: PunchProfile (NatType, anwani za candidates, remote_nonce)
  end
  Note over A,B: Wakati pande zote zinaanza hole-punching pamoja, collision deadlock huwaishwa kwa stateless local_nonce > remote_nonce

  alt Sharti la direct limekithiwa
    Note over A,B: Michoro hutengenezwa kulingana na matrix ya NAT 9x9 (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate signaling ya pamoja ya scheduled
    B-->>A: PunchStrategy::respond kumjibu na ku-bind socket ya mahali
    A<-->B: Utafiti wa parallel kwa handle moja na uchambuzi wa PunchPacket
    Note over A,B: Mabadiliko ya zero-fd ya kutuma Vec<PunchedPath> hadi mpath-core multi-path aggregation
  else Uzuiaji wa symmetric wall au timeout ya njia
    Note over A,B: Ingia kwenye backoff na ulinzi wa blacklist, kuweka RelayLink kama njia ya kughairi
  end
```

## Muundo wa Async na Zero-Copy

- Mhamajio ya ownership ya completion: `AsyncLink<B: OwnedBuf>` inarudisha ownership ya buffer njia ileile kupitia `send_to(dst, buf)` na `recv_from(buf)`, pamoja na `SlabPage` na `LocalSlabPool` kufikia zero-heap-allocation ya steady-state, kwenye Linux inawezesha `UDP_SEGMENT` kiotomatiki, na kufanya kazi bila shida kwenye Windows na macOS.
- Ukarabani wa control-plane na data-plane: `ControlBootstrap` na `ControlChannel` hudhirimu msako wa kwanza wa signaling bootstrap na usambazaji wa ujumbe usioingiliana, ikilingana na SSH stdio, relay, usafirishaji wa kumpangilia au direct bootstrap.
- Hole-punching ya symmetric inayohamishika: `PunchStrategy<B, H>` inafunga pamoja `initiate` ya mhusika wa kufanya kwanza na `respond` ya mhusika wa kupokea; Cone, Sym (ikiwa na EasyTier 84/25 socket array na full-cycle LCG port spraying) na TCP simultaneous open strategies zote zimeingizwa kwenye `mpath-punch`; `DualStackProfile` inashindana pamoja kwa chaneli nne huru: public IPv4, public IPv6, overlay/internal IPv4 (Tailscale / LAN) na overlay IPv6; chaneli ya kwanza inayotofikia inajenga session, chaneli nyingine zinajungunuliwa kwa online hot-aggregation kupitia `HioMpPathAdder`; njia ya MTU hutumia IPv4 `1340->1472 B` na IPv6/overlay `1200->1452 B` kumtambua, pamoja na `dont_frag_ok` ulinzi, `EMSGSIZE` zero-RTT upper-bound narrowing na mixed-flow blackhole detection ya on-demand downgrade re-probing.
- Njia nyingi ya async isiyo-block na congestion scheduling kwa stream: kila njia ya blocking inapumziwa kwa async TX task huru, ukatoa head-of-line blocking ya njia polepole; `StreamClass` inatoa `Highspeed` kwa streams za throughput ya juu na on-demand (latency gradient na random loss decoupling, trTCM rate-limit adaptive unlock re-probing), inatoa `Smooth` kwa background sync streams, pamoja na ECF/BLEST heterogeneous RTT scheduling kuoa public network na low-latency tunnel mixed-run head-of-line blocking; TCP sub-paths zenye `RELIABLE_STREAM` zinasahau packet-level retransmission na secondary congestion control.

## Chaguo la Simulation ya Mtandao na Framework ya Ndani

Ulinganisho wa mitambo ya kawaida ya simulation ya mtandao ya Rust kama ifuatavyo:

| Mfumo                    | Mchakato wa uendeshaji                                                | Tabaka la matumizi                                     | Kufaa na `hio` na state machine ya usafirishaji                                                                                                                     |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Mdundo wa virtual time sanifu na queues zinazoshikunwa                | UDP / QUIC protocol stack                              | Ndio karibu zaidi na mtazamo, ila sio native-compatible na `AsyncLink<OwnedBuf>` na multi-path NAT matrix                                                           |
| `turmoil`                | Ku-intercept `tokio::net` kuingiza latency na loss                    | Tokio distributed services                             | Imeshikwa na `tokio`, siyo salihishwa kwa sans-I/O na `hio`                                                                                                         |
| `madsim`                 | Kubadilisha Tokio runtime na kucheza clock na random source           | Tokio cluster deterministic testing                    | Imeshikwa sana na `tokio`, ikileta coupling kubwa ya runtime                                                                                                        |
| `Linkem`                 | Linux `netns` na kernel `netem` virtual NIC                           | Linux real binary black-box stress test                | Inategemea Linux root permissions, haiwezi kughairi kwa milliseconds kwenye macOS mahali                                                                            |
| [mpath-sim](./mpath-sim) | Mdundo wa discrete event sanifu, `LinkProfile` na 9-state virtual NAT | Protocol kernel, hole-punching machine na `hio` driver | Zero external runtime dependencies, inaruhusu msisikivu ya milliseconds ya WAN packet loss, ISP token-bucket rate limiting na NAT hole-punching ndani ya sekunde 10 |

Simu ya package imeundwa kama `publish = false` kwenye `Cargo.toml`; matatizo huandaliwa kwanza kwenye [mpath-sim](./mpath-sim) kwa offline reproduction na urekebishaji, kisha multi-host public network ujaribio halisi.

## Orodha ya Modules

Workspace ina pakiti 17 zenye cohesion ya juu, zote zikiwa na zero `Arc` / `Mutex` / atomic variables na `ihash` static gate yote:

### Viungo vya Mazingira na Tabaka la Protokoli

- [mpath-codec](./mpath-codec): codec ya binary, inayofafanua `Reader`, `Writer`, `Encode` na `Decode`.
- [mpath-link](./mpath-link): modeli ya anwani za link na capability bits isiyo na runtime coupling, inayofafanua zero-copy async `AsyncLink<B: OwnedBuf>`.
- [mpath-ctl](./mpath-ctl): abstraction ya control-plane bootstrap na signaling channel iliyopangwa, inayofafanua `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` na domain-separated `ControlMsg`.
- [mpath-doh](./mpath-doh): resolver ya multi-source RFC 8484 DoH kulingana na `hio`, ikiwa na bootstrap IP whitelist ya ndani na nje, hedging race na poison filtering.
- [mpath-nat](./mpath-nat): modeli ya 9-state `NatType`, RFC 5389 STUN codec, `NatClassifier` na NAT-PMP (RFC 6886) / PCP (RFC 6887) stateless codec.
- [mpath-pubip](./mpath-pubip): dual-stack public IPv4 / IPv6 probing, overlay network (Tailscale/WireGuard) address track extraction, BT IPv6 Mainline DHT (BEP 32 / BEP 42) na university mirror cold start, cross-platform disconnection event listening na cross-core SPSC cache.
- [mpath-obfs](./mpath-obfs): inayolipa kasi ya `ihash` obfuscation header (20 bytes) na single-pass hardware `AES-128/256-GCM` / `AEGIS-128L` AEAD (32 bytes), ikikusanya `O(1)` session demultiplexing na `2048`-bit sliding window anti-replay.

### Tabaka la Congestion Control, Kernel, Hole-Punching na Runtime

- [mpath-cc](./mpath-cc): congestion control engine ya multi-strategy static enumeration (`Congestion` inayo-promote shared `CoreState`, ikiwa na michoro ya `Highspeed`, `Smooth`, `Balanced`, `Fixed` na hot-switching).
- [mpath-core](./mpath-core): state machine safi ya sans-I/O multi-path ARQ, inayotoa independent packet number space, `FlightRing` fixed-length circular in-flight tracking, sliding bitmap `RecvBitmap`, cross-path 64-bit `SNACK`, `ACK_FREQUENCY` downshift, `SkipSeq` retirement, `RELIABLE_STREAM` bypass, micro-redundancy tail packet cloning na `on_datagram_bytes` zero-copy receive path.
- [mpath-punch](./mpath-punch): dual-stack concurrent hole-punching coordination na multi-strategy implementation, ikiwa na `DualStackProfile`, `PunchCoordinator` pamoja na michoro ya Cone UDP (`0x0200`), symmetric NAT prediction sweep (`0x0300`) na TCP simultaneous open (`0x0400`).
- [mpath-hio](./mpath-hio): single-core zero-copy async runtime na transport carrier kulingana na `hio`, inayotoa `SlabPage`, `LocalSlabPool`, batch TX/RX na `UDP_SEGMENT` / `ECN_ECT0` offload, 4-level bitmap `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` dynamic hot-add paths na dead-path slot reclamation na `MpShardHandle`.
- [mpath-boot](./mpath-boot): reusable dual-stack 4-channel hole-punching, UDP racing, TCP simultaneous open, hot convergence na roaming bootstrap layer, kwa vifaa vya juu kama `msync` na `bbb` viingie moja kwa moja.
- [mpath-ssh](./mpath-ssh): async SSHv2 control-plane channel iliyoundwa kwa native `hio`, isilosidi external `ssh` process ili kutoa `ControlMsg` kupitia stdio.

### Terminals ya Programu, Engine ya Sync na Simu ya Package

- [bbb-term](./bbb-term): terminal state machine isiyo na runtime dependencies (VT parser, Screen grid diff calculation, ANSI incremental rendering na local speculative echo engine).
- [bbb](./bbb): cross-platform multi-path weak-network interactive terminal na single-line command execution tool, ikiwa na `mpath-boot` all-channel hole-punching, `bbb-term` predictive echo na seamless auto-reconnect.
- [msync](./msync): high-speed multi-path incremental sync engine kulingana na FastCDC chunking, range digest comparison, zero-RTT incremental push, `Rc<[ChunkMeta]>` na per-core SPSC `ComputePool`, adaptive `zstd` passthrough, SSH control bootstrap, OS random fixed multi-port pool na decoupled UDP/TCP concurrency.
- [mpath-sim](./mpath-sim): deterministic discrete-event network simulation, ISP token-bucket rate limiting, `ChannelData` multiplexed relay `RelayLink`, 9-state virtual NAT na end-to-end fault injection na NAT hole-punching test package (`publish = false`).
