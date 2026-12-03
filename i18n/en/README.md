# Multi-Path, Multi-Carrier Transport Architecture

`mpath` is a standalone multi-path transport protocol stack for high-latency, high-packet-loss, and resource-constrained cross-platform nodes. It adopts `hio`'s unified completion-based/ready-based async driver and zero-copy buffer pool, decoupling control-plane bootstrap, NAT hole punching, multi-carrier I/O, and per-stream congestion control into a pluggable crate family.

## Module Boundaries and Dependency Topology

```mermaid
flowchart TD
  App["Upper-layer application or virtual network"] --> Boot["mpath-boot (dual-stack 4-channel hole punching, STUN, TCP simultaneous open and multiplexing bootstrap)"]
  Msync["msync (multi-path incremental sync engine and CLI)"] --> Boot
  Bbb["bbb (cross-platform multi-path weak-network terminal with local prediction and seamless reconnection)"] --> Boot
  Bbb --> BbbTerm["bbb-term (pure state-machine VT parsing, diff sync, and local prediction)"]
  Boot --> Hio["mpath-hio (hio zero-copy runtime, UDP/TCP carriers, and assembly layer)"]
  Boot --> Obfs["mpath-obfs (ihash-based stream obfuscation and O(1) session demultiplexing)"]
  Boot --> Punch["mpath-punch (dual-stack hole-punching strategies, DualStackProfile, and coordinator)"]
  Boot --> PubIp["mpath-pubip (dual-stack public IP detection, BT IPv6 DHT, and network monitoring)"]
  Boot --> Ssh["mpath-ssh (native hio SSHv2 control channel)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (multi-source DoH resolution and anti-poisoning filter)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O multi-path state machine)"]
  Hio --> Ctl["mpath-ctl (control bootstrap and unified signaling)"]
  Hio --> Punch
  Hio --> Link["mpath-link (link addresses and AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion and multi-strategy static enum)"]

  Sim["mpath-sim (publish=false discrete network simulation and relay multiplexing)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Control-Plane Coordination and Hole-Punching Flow

`mpath-ctl` depends only on `mpath-codec` and `thiserror`, with no coupling to NAT classification, hole-punching strategies, or the data plane. All signaling is isolated into separate routing namespaces via the unified message envelope `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }`:

- `0x0000..=0x00FF`: Session initialization and multi-path metadata negotiation
- `0x0100..=0x01FF`: Hole-punching capability profile exchange and dual-end collision-avoidance coordination
- `0x0200..=0x02FF`: Cone UDP multi-port coordinated hole-punching signaling
- `0x0300..=0x03FF`: Symmetric NAT port prediction and frequency-sweep hole-punching signaling
- `0x0400..=0x04FF`: TCP simultaneous-open coordination signaling
- `0x8000..=0xFFFF`: Upper-layer application-specific control extensions

```mermaid
sequenceDiagram
  participant A as Node A (mpath-hio / simulation)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Node B

  A->>Ctl: Establish control channel (SSH stdio / relay / direct)
  Ctl-->>B: Establish bidirectional reliable control channel
  Note over A,B: Fallback path ready; session can be established via RelayLink with zero wait

  par Phase 1: Profile exchange and role arbitration (0x0100)
    A->>B: PunchProfile (NatType, candidate addresses, local_nonce)
    B->>A: PunchProfile (NatType, candidate addresses, remote_nonce)
  end
  Note over A,B: When both sides initiate hole punching simultaneously, break the collision deadlock statelessly via local_nonce > remote_nonce

  alt Direct-connect conditions met
    Note over A,B: Select strategy per the 9×9 NAT matrix (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate coordinated timed signaling
    B-->>A: PunchStrategy::respond acknowledges and binds local socket
    A<-->B: Concurrent probing on the same handle and PunchPacket verification
    Note over A,B: Zero-fd handoff of Vec<PunchedPath> to mpath-core for multi-path aggregation
  else Symmetric wall blockage or path-timeout backoff
    Note over A,B: Enter backoff and blacklist protection; retain RelayLink as fallback path
  end
```

## Async and Zero-Copy Design

- Completion-based ownership transfer: `AsyncLink<B: OwnedBuf>` returns buffer ownership along the original path via `send_to(dst, buf)` and `recv_from(buf)`, and, combined with `SlabPage` and `LocalSlabPool`, achieves steady-state zero heap allocation. On Linux, `UDP_SEGMENT` bulk transmission is enabled automatically; on Windows and macOS it runs seamlessly.
- Control-plane / data-plane decoupling: `ControlBootstrap` and `ControlChannel` handle only initial signaling bootstrap and decoupled message dispatch, adapting to SSH stdio, relay, custom transport, or direct-connect bootstrap.
- Symmetric pluggable hole punching: `PunchStrategy<B, H>` uniformly encapsulates the active side's `initiate` and the passive side's `respond`. The Cone, Sym (including EasyTier 84/25 socket arrays and full-cycle LCG port spraying), and TCP simultaneous-open strategies are all consolidated into `mpath-punch`. `DualStackProfile` concurrently races four independent channels — public IPv4, public IPv6, overlay/LAN IPv4 (Tailscale / LAN), and overlay IPv6; the first channel to hit establishes the session, while remaining channels are hot-aggregated online via `HioMpPathAdder`. Path MTU uses family-differentiated probing: IPv4 `1340->1472 B` and IPv6/overlay `1200->1452 B`, combined with `dont_frag_ok` guard, `EMSGSIZE` zero-RTT upper-bound narrowing, and mixed-flow blackhole detection to trigger on-demand downgrade re-probing.
- Non-blocking async multi-path with per-stream congestion scheduling: each blocking path is drained by an independent TX task, eliminating head-of-line blocking on slow paths. `StreamClass` assigns `Highspeed` to high-throughput and on-demand streams (latency-gradient and random-packet-loss decoupling, trTCM rate-limit adaptive unlock re-probing), and `Smooth` to background sync streams, coordinated with ECF/BLEST heterogeneous RTT scheduling to prevent reordering stalls from public-network and low-latency tunnel mixed traffic. TCP sub-paths declaring `RELIABLE_STREAM` skip packet-level retransmission and secondary congestion control.

## Network Simulation Selection and Built-In Framework

Comparison of common Rust network simulation approaches:

| Approach                 | Mechanism                                                                  | Target Layer                                            | Fit with `hio` and the transport state machine                                                                                                             |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Deterministic virtual clock with composable queues                         | UDP / QUIC protocol stack                               | Closest in approach, but does not natively adapt to `AsyncLink<OwnedBuf>` or the multi-path NAT matrix                                                     |
| `turmoil`                | Intercepts `tokio::net` to inject latency and loss                         | Tokio distributed services                              | Tied to `tokio`; not applicable to sans-I/O or `hio`                                                                                                       |
| `madsim`                 | Replaces the Tokio runtime and hijacks the clock and RNG                   | Tokio cluster deterministic testing                     | Strongly bound to `tokio`; introduces heavy runtime coupling                                                                                               |
| `Linkem`                 | Linux `netns` and kernel `netem` virtual NICs                              | Linux real-binary black-box load testing                | Requires Linux root privileges; cannot locally reproduce at millisecond granularity on macOS                                                               |
| [mpath-sim](./mpath-sim) | Deterministic discrete-event clock, `LinkProfile`, and 9-state virtual NAT | Protocol core, hole-punching machines, and `hio` driver | Zero external runtime dependencies; supports millisecond-level reproduction of WAN loss, ISP token-bucket rate limiting, and NAT hole punching within 10 s |

The simulation package sets `publish = false` in `Cargo.toml`. Issues are first reproduced and fixed offline in [mpath-sim](./mpath-sim) before proceeding to multi-node public-network testing.

## Module Inventory

The workspace contains 17 highly cohesive packages, all enforcing a zero-`Arc` / `Mutex` / atomics policy and a full `ihash` static gate:

### Foundation Interfaces and Protocol Layer

- [mpath-codec](./mpath-codec): Binary codec defining `Reader`, `Writer`, `Encode`, and `Decode`.
- [mpath-link](./mpath-link): Runtime-agnostic link-address and capability-bit model, defining the zero-copy async `AsyncLink<B: OwnedBuf>`.
- [mpath-ctl](./mpath-ctl): Decoupled control-plane bootstrap and signaling-channel abstractions, defining `ControlBootstrap`, `ControlChannel`, `PeerEndpoint`, and namespaced `ControlMsg`.
- [mpath-doh](./mpath-doh): `hio`-based multi-source RFC 8484 DoH resolver with built-in domestic and international bootstrap IP allowlists, hedged racing, and poisoning filters.
- [mpath-nat](./mpath-nat): 9-state `NatType` model, RFC 5389 STUN codec, `NatClassifier`, and stateless NAT-PMP (RFC 6886) / PCP (RFC 6887) codec.
- [mpath-pubip](./mpath-pubip): Dual-stack public IPv4 / IPv6 detection, overlay (Tailscale/WireGuard) address lane extraction, BT IPv6 Mainline DHT (BEP 32 / BEP 42) with academic-mirror cold start, cross-platform disconnection event monitoring, and cross-core SPSC cache.
- [mpath-obfs](./mpath-obfs): Supports ultra-fast `ihash` obfuscation headers (20 bytes) and single-pass hardware `AES-128/256-GCM` / `AEGIS-128L` AEAD (32 bytes), combined with `O(1)` session demultiplexing and a `2048`-bit sliding-window anti-replay mechanism.

### Congestion Control, Core, Hole-Punching, and Runtime Layer

- [mpath-cc](./mpath-cc): Multi-strategy static-enum congestion-control engine (`Congestion` promotes shared `CoreState`, covering `Highspeed`, `Smooth`, `Balanced`, and `Fixed` strategies with hot switching).
- [mpath-core](./mpath-core): Pure sans-I/O multi-path ARQ state machine providing an independent packet-number space, `FlightRing` fixed-length ring in-flight tracking, sliding-bitmap `RecvBitmap`, cross-path 64-bit `SNACK`, `ACK_FREQUENCY` downscaling, `SkipSeq` retirement, `RELIABLE_STREAM` bypass, micro-redundant tail-packet cloning, and an `on_datagram_bytes` zero-copy receive path.
- [mpath-punch](./mpath-punch): Dual-stack concurrent hole-punching coordination and multi-strategy implementation, with built-in `DualStackProfile`, `PunchCoordinator`, and strategies for Cone UDP (`0x0200`), symmetric NAT predictive frequency sweep (`0x0300`), and TCP simultaneous open (`0x0400`).
- [mpath-hio](./mpath-hio): `hio`-based single-core zero-copy async runtime and transport carriers, providing `SlabPage`, `LocalSlabPool`, bulk I/O with `UDP_SEGMENT` / `ECN_ECT0` offload, 4-level bitmap `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` dynamic hot-path addition with dead-path slot reclamation, and `MpShardHandle`.
- [mpath-boot](./mpath-boot): Reusable dual-stack 4-channel hole-punching, UDP racing, TCP simultaneous open, hot aggregation, and roaming bootstrap layer for direct integration by upper-layer tools such as `msync` and `bbb`.
- [mpath-ssh](./mpath-ssh): `hio`-native async SSHv2 control-plane channel that transports `ControlMsg` over stdio without spawning an external `ssh` process.

### Application Terminals, Sync Engine, and Simulation Package

- [bbb-term](./bbb-term): Runtime-free terminal state machine (VT parser, screen-grid diff computation, ANSI incremental rendering, and local speculative echo engine).
- [bbb](./bbb): Cross-platform multi-path weak-network interactive terminal and single-line command execution tool, combining `mpath-boot` full-channel hole punching, `bbb-term` predictive echo, and seamless automatic reconnection.
- [msync](./msync): Multi-path high-speed incremental sync engine built on FastCDC chunking, range-digest comparison, zero-RTT incremental direct push, `Rc<[ChunkMeta]>` with per-core SPSC `ComputePool`, adaptive `zstd` pass-through, SSH control bootstrap, OS-randomized fixed multi-port pools, and decoupled UDP/TCP concurrency.
- [mpath-sim](./mpath-sim): Deterministic discrete-event network simulation, ISP token-bucket rate limiting, `ChannelData` relay-multiplexed `RelayLink`, 9-state virtual NAT, and end-to-end fault-injection and NAT hole-punching test package (`publish = false`).
