# Arkitektura ng Multi-path at Multi-carrier na Transport

`mpath` ay isang nakakalaya na multi-path na transport protocol stack para sa mga cross-platform node na may mataas na latency, mataas na packet loss, at mahahina ang computational power, gumagamit ng `hio` completion-style/ready-style na unified asynchronous driver at zero-copy buffer pool, na hihiwalay ang control-plane connection, NAT traversal hole-punching, multi-carrier I/O, at per-flow congestion control bilang pluggable na pamilya ng crate.

## Mga Hangganan ng Modulo at Topolohiya ng Dependency

```mermaid
flowchart TD
  App["Mataas na aplikasyon o virtual network"] --> Boot["mpath-boot (dual-stack 4-channel hole-punching, STUN, TCP simultaneous open, at reuse bootstrap)"]
  Msync["msync (multi-path incremental sync engine at command line)"] --> Boot
  Bbb["bbb (cross-platform multi-path weak-network terminal, local prediction, at seamless reconnect)"] --> Boot
  Bbb --> BbbTerm["bbb-term (pure state-machine VT parsing, diff sync, at local prediction)"]
  Boot --> Hio["mpath-hio (hio zero-copy runtime, UDP/TCP carrier, at assembly layer)"]
  Boot --> Obfs["mpath-obfs (ihash-based stream obfuscation at O(1) session demultiplexing)"]
  Boot --> Punch["mpath-punch (dual-stack hole-punching strategy, DualStackProfile, at coordinator)"]
  Boot --> PubIp["mpath-pubip (dual-stack public-network probing, BT IPv6 DHT, at network listener)"]
  Boot --> Ssh["mpath-ssh (native hio SSHv2 control channel)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (multi-source DoH resolution at anti-poisoning filter)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O multi-path state machine)"]
  Hio --> Ctl["mpath-ctl (control bootstrap at unified signaling)"]
  Hio --> Punch
  Hio --> Link["mpath-link (link address at AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion at multi-policy static enum)"]

  Sim["mpath-sim (publish=false discrete-event network simulation at relay reuse)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Pagsasama-sama ng Control Layer at Proseso ng Hole-Punching

`mpath-ctl` ay umiiba lamang sa `mpath-codec` at `thiserror`, walang coupling sa NAT classification, hole-punching strategy, o data plane. Ang iba't ibang signaling ay hihihiwalay ang routing space gamit ang unified message envelope `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }`:

- `0x0000..=0x00FF`: pag-setup ng session at negotiation ng multi-path metadata
- `0x0100..=0x01FF`: pagpapalit ng punching capability profile at anti-collision coordination sa dalawang dulo
- `0x0200..=0x02FF`: Cone UDP multi-port coordinated hole-punching signaling
- `0x0300..=0x03FF`: symmetric NAT port prediction at sweep-frequency punching signaling
- `0x0400..=0x04FF`: TCP simultaneous open coordination signaling
- `0x8000..=0xFFFF`: custom control extension ng upper layer

```mermaid
sequenceDiagram
  participant A as Node A (mpath-hio / simulation)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Node B

  A->>Ctl: Pagtatag ng control channel (SSH stdio / relay / direct)
  Ctl-->>B: Pagtatag ng bidirectional reliable control channel
  Note over A,B: Handa na ang fallback path, maaaring mag-establish ng session sa pamamagitan ng RelayLink nang walang paghihintay

  par Phase 1: Pagpapalit ng profile at role arbitration (0x0100)
    A->>B: PunchProfile (NatType, candidate addresses, local_nonce)
    B->>A: PunchProfile (NatType, candidate addresses, remote_nonce)
  end
  Note over A,B: Kapag sabay-sabay na nag-initiate ng punching ang dalawang panig, hihihiwalay ang anti-collision deadlock nang walang estado gamit ang local_nonce > remote_nonce

  alt Kumpleto ang mga kondisyon ng direct connection
    Note over A,B: Piliin ang strategy ayon sa 9x9 NAT matrix (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate coordinated timed signaling
    B-->>A: PunchStrategy::respond at i-bind ang local socket
    A<-->B: Sabay-sabay na probing sa iisang handle at pag-verify ng PunchPacket
    Note over A,B: Zero fd switch, ipasa ang Vec<PunchedPath> sa mpath-core para sa multi-path aggregation
  else Block ng symmetric wall o path timeout backoff
    Note over A,B: Pasok sa backoff at blacklist protection, panatilihin ang RelayLink bilang fallback path
  end
```

## Asynchronous at Zero-Copy Design

- Completion-based na ownership transfer: ang `AsyncLink<B: OwnedBuf>` ay binabalik ang ownership ng buffer gamit ang `send_to(dst, buf)` at `recv_from(buf)`, pinagsama sa `SlabPage` at `LocalSlabPool` para sa steady-state na zero heap allocation, awtomatikong nag-e-enable ng `UDP_SEGMENT` batch operations sa Linux, at seamless ang pagtaas sa Windows at macOS.
- Hihiwalay ang control plane at data plane: ang `ControlBootstrap` at `ControlChannel` ay responsable lamang sa initial signaling connection at decoupled na message dispatch, na umaanod sa SSH stdio, relay, custom transport, o direct connection bootstrap.
- Symmetric na pluggable hole-punching: ang `PunchStrategy<B, H>` ay i-encapsulate ang active side na `initiate` at passive side na `respond`, ang Cone, Sym (kasama ang EasyTier 84/25 socket array at full-cycle LCG port spraying), at TCP simultaneous open strategies ay lahat nakasama sa `mpath-punch`; ang `DualStackProfile` ay sabay-sabay na sumasabay sa apat na independent channel: public IPv4, public IPv6, overlay/internal IPv4 (Tailscale / LAN), at overlay IPv6; ang unang hit ay nag-e-establish ng session, at ang natirang mga channel ay hot-aggregated online sa pamamagitan ng `HioMpPathAdder`; ang path MTU ay gumagamit ng IPv4 `1340->1472 B` at IPv6/overlay `1200->1452 B` na pamilya-distinction probing, pinagsama sa `dont_frag_ok` protection, `EMSGSIZE` zero RTT upper-bound narrowing, at hybrid-flow blackhole detection para sa on-demand downgrade re-probing.
- Async na non-blocking multi-path at per-flow congestion scheduling: bawat blocking path ay drain nang asynchronously sa pamamagitan ng independent TX task, tinatanggal ang slow-path head-of-line blocking; ang `StreamClass` ay nag-aassign ng `Highspeed` (latency-gradient at random-packet-loss decoupling, trTCM rate-limit adaptive unlock re-probing) sa high-throughput at VOD streams, nag-aassign ng `Smooth` sa background sync streams, at pinagsama sa ECF/BLEST heterogeneous RTT scheduling upang maiwasan ang public-network at low-latency tunnel mixed-runs na mag-trigger ng reordering blocking; ang mga TCP sub-paths na nagde-declare ng `RELIABLE_STREAM` ay lalaktain ang packet-level retransmission at secondary congestion control.

## Simulation ng Network at Built-in Framework

Narito ang paghahambing ng karaniwang Rust network simulation solutions:

| Solution                 | Mechanism ng operasyon                                                      | Applicable layer                                   | Katugma sa `hio` at transport state machine                                                                                                                        |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Deterministic na virtual clock at composable queues                         | UDP / QUIC protocol stack                          | Pinakamalapit ang approach, ngunit hindi natively na nakaka-adapt sa `AsyncLink<OwnedBuf>` at multi-path NAT matrix                                                |
| `turmoil`                | In-i-intercept ang `tokio::net` upang i-inject ang delay at packet loss     | Tokio distributed services                         | Bound sa `tokio`, hindi applicable sa sans-I/O at `hio`                                                                                                            |
| `madsim`                 | Palipunan ang Tokio runtime at i-hijack ang clock at random source          | Tokio cluster deterministic testing                | Matibay na bound sa `tokio`, nagdadala ng mabigat na runtime coupling                                                                                              |
| `Linkem`                 | Linux `netns` at kernel `netem` virtual NIC                                 | Linux real binary blackbox stress test             | Depende sa Linux root privileges, hindi ma-reproduce sa millisecond level locally sa macOS                                                                         |
| [mpath-sim](./mpath-sim) | Deterministic na discrete-event clock, `LinkProfile` at 9-state virtual NAT | Protocol kernel, punching machine, at `hio` driver | Zero external runtime dependency, sumusuporta sa millisecond-level reproduction ng WAN packet loss, ISP token-bucket rate limiting, at NAT punching sa loob ng 10s |

Ang simulation package ay may `publish = false` sa `Cargo.toml`; ang mga isyu ay muna ma-reproduce at ma-fix offline sa [mpath-sim](./mpath-sim), bago ang multi-node public-network testing.

## Listahan ng Mga Modulo

Ang workspace ay may 17 na high-cohesion na pakete, kumpleto ang zero `Arc` / `Mutex` / atomic variables at kumpleto ang `ihash` static gates na naka-enable:

### Mga Pangunahing Interpice at Protocol Layer

- [mpath-codec](./mpath-codec): binary codec, nagtatakda ng `Reader`, `Writer`, `Encode`, at `Decode`.
- [mpath-link](./mpath-link): runtime-uncoupled na link address at capability-bit model, nagtatakda ng zero-copy na asynchronous `AsyncLink<B: OwnedBuf>`.
- [mpath-ctl](./mpath-ctl): decoupled na control-plane connection at signaling channel abstraction, nagtatakda ng `ControlBootstrap`, `ControlChannel`, `PeerEndpoint`, at per-domain na `ControlMsg`.
- [mpath-doh](./mpath-doh): `hio`-based na multi-source RFC 8484 DoH resolver, built-in na domestic/foreign bootstrap IP whitelist, hedged racing, at poisoning filter.
- [mpath-nat](./mpath-nat): 9-state na `NatType` model, RFC 5389 STUN codec, `NatClassifier`, at NAT-PMP (RFC 6886) / PCP (RFC 6887) na stateless codec.
- [mpath-pubip](./mpath-pubip): dual-stack na public IPv4 / IPv6 probing, overlay network (Tailscale/WireGuard) na address split extraction, BT IPv6 Mainline DHT (BEP 32 / BEP 42) at university mirror cold start, cross-platform na disconnection event listener, at cross-core SPSC cache.
- [mpath-obfs](./mpath-obfs): sumusuporta sa ultra-fast na `ihash` obfuscation header (20 bytes) at single-pass na hardware `AES-128/256-GCM` / `AEGIS-128L` AEAD (32 bytes), pinagsama sa `O(1)` na session demultiplexing at `2048`-bit na sliding-window anti-replay.

### Congestion Control, Kernel, Punching, at Runtime Layer

- [mpath-cc](./mpath-cc): multi-policy na static-enum congestion control engine (ang `Congestion` ay nag-a-promote ng shared `CoreState`, sumasaklaw sa `Highspeed`, `Smooth`, `Balanced`, `Fixed` strategies at hot switching).
- [mpath-core](./mpath-core): pure sans-I/O multi-path ARQ state machine, naglalaang independent na packet-number space, `FlightRing` fixed-length ring in-flight tracking, sliding-bitmap na `RecvBitmap`, cross-path 64-bit `SNACK`, `ACK_FREQUENCY` frequency reduction, `SkipSeq` retirement, `RELIABLE_STREAM` bypass, micro-redundant tail-packet cloning, at `on_datagram_bytes` zero-copy receive path.
- [mpath-punch](./mpath-punch): dual-stack na concurrent hole-punching coordination at multi-policy implementation, built-in na `DualStackProfile`, `PunchCoordinator`, at Cone UDP (`0x0200`), symmetric NAT prediction sweep-frequency (`0x0300`), TCP simultaneous open (`0x0400`) strategies.
- [mpath-hio](./mpath-hio): `hio`-based na single-core zero-copy async runtime at transport carrier, naglalaang `SlabPage`, `LocalSlabPool`, batch I/O at `UDP_SEGMENT` / `ECN_ECT0` offload, 4-level bitmap `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` dynamic hot-add path, dead-path slot reclamation, at `MpShardHandle`.
- [mpath-boot](./mpath-boot): reusable na dual-stack 4-channel hole-punching, UDP racing, TCP simultaneous open, hot aggregation, at roaming bootstrap layer, para sa direct access ng mga upper-layer tool tulad ng `msync` at `bbb`.
- [mpath-ssh](./mpath-ssh): `hio`-based na natively-implemented async SSHv2 control-plane channel, makakapag-transport ng `ControlMsg` gamit ang stdio nang walang pag-spawn ng external `ssh` process.

### Mga Application Terminal, Sync Engine, at Simulation Package

- [bbb-term](./bbb-term): runtime-independent na terminal state machine (VT parser, Screen grid diff computation, ANSI incremental rendering, at local speculative echo engine).
- [bbb](./bbb): cross-platform na multi-path weak-network interactive terminal at single-line command execution tool, pinagsama ng `mpath-boot` full-channel hole-punching, `bbb-term` predictive echo, at seamless automatic reconnection.
- [msync](./msync): FastCDC chunking, range summary comparison, zero-RTT incremental direct push, `Rc<[ChunkMeta]>` at per-core SPSC `ComputePool`, adaptive na `zstd` passthrough, SSH control bootstrap, OS-randomized na fixed multi-port pool, at decoupled na UDP/TCP concurrent multi-path high-speed incremental sync engine.
- [mpath-sim](./mpath-sim): deterministic na discrete-event network simulation, ISP token-bucket rate limiting, `ChannelData` relay reuse na `RelayLink`, 9-state virtual NAT, at end-to-end fault injection at NAT punching test package (`publish = false`).
