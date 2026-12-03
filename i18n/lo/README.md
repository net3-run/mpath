# ແບບໂຄງສ້າງການສົ່ງຂໍ້ມູນຫຼາຍເສັ້ນທາງ ແລະ ຫຼາຍຕົວທຳເນາະ

`mpath` ແມ່ນ ສຳຕະນະໂປໂຕຄອນການສົ່ງຂໍ້ມູນຫຼາຍເສັ້ນທາງເອກະອິດ ທີ່ອອກແບບສຳລັບໜ່ວຍງານ cross-platform ທີ່ມີຄ່າ latency ສູງ, ອັດຕາ packet loss ສູງ ແລະ ຄວາມສາມາດຄຳນວນອ່ອນ, ໃຊ້ `hio` ຫຼັກການນຳພາ async ແບບ completion/ready ເປັນໜຶ່ງ ແລະ buffer pool zero-copy, ແຍກ control plane ສ້າງການເຊື່ອມຕໍ່, NAT traversal punching, ຫຼາຍຕົວທຳເນາະ ສົ່ງຮັບ ແລະ ການຄວບຄຸມ congestion ແຕ່ລະໂລຫິດ ເປັນ plug-in crate family ທີ່ແຍກກັນໄດ້.

## ຂອບເຂດໂມດູນ ແລະ ວັດທະນະທຳປະເພ�ຄວາມຕ້ອງການ

```mermaid
flowchart TD
  App["ແອັບລິເຄຊັນລະດັບເທິ ຫຼື overlay network"] --> Boot["mpath-boot (dual-stack 4 ຊ່ອງ punch, STUN, TCP simultaneous open ແລະ reuse bootstrap)"]
  Msync["msync (ຫຼາຍເສັ້ນທາງ incremental sync engine ແລະ command line)"] --> Boot
  Bbb["bbb (terminal ຫຼາຍເສັ້ນທາງ cross-platform ສຳລັບເຮັດເຊີວອ່ອນ, ຄາດຄະເນທ້ອງຖິ່ນ ແລະ ຕໍ່ຄືນທີ່ບໍ່ມີການປ່ຽນແປງ)"] --> Boot
  Bbb --> BbbTerm["bbb-term (pure state machine VT parser, diff sync ແລະ ຄາດຄະເນທ້ອງຖິ່ນ)"]
  Boot --> Hio["mpath-hio (hio zero-copy runtime, UDP/TCP ຕົວທຳເນາະ ແລະ ຊັ້ນ assembly)"]
  Boot --> Obfs["mpath-obfs (ihash-based flow obfuscation ແລະ O(1) session demultiplexing)"]
  Boot --> Punch["mpath-punch (dual-stack punch ສະເທັດ, DualStackProfile ແລະ coordinator)"]
  Boot --> PubIp["mpath-pubip (dual-stack public network probing, BT IPv6 DHT ແລະ ຄິ່ງວັດ ເຮັດເຊີວ)"]
  Boot --> Ssh["mpath-ssh (native hio SSHv2 control channel)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (multi-source DoH resolution ແລະ anti-poisoning filtering)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O ຫຼາຍເສັ້ນທາງ state machine)"]
  Hio --> Ctl["mpath-ctl (control bootstrap ແລະ unified signaling)"]
  Hio --> Punch
  Hio --> Link["mpath-link (link address ແລະ AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion ແລະ multi-policy static enum)"]

  Sim["mpath-sim (publish=false discrete network simulation ແລະ reuse relay)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## ການປະກອບເຂົ້າກັນ ທຳ ແລະ ແຕ້ມຂອງການກະດານ ໃນ control layer

`mpath-ctl` ອີງໃສ່ `mpath-codec` ແລະ `thiserror` ເທົ່ານັ້ນ, ບໍ່ມີ coupling ກັບ NAT classification, punch ສະເທັດ ຫຼື data plane. ສັນຍານທຸກປະເພດ ເດີນທາງຜ່ານ message envelope ເປັນໜຶ່ງ `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` ເພື່ອແຍກ route space:

- `0x0000..=0x00FF`: ການປະຕິບັດ session ແລະ ຫຼາຍເສັ້ນທາງ meta info negotiation
- `0x0100..=0x01FF`: ການແບ່ງປັນ punch capability profile ແລະ dual-end anti-collision coordination
- `0x0200..=0x02FF`: Cone UDP ຫຼາຍ port coordinated punch signaling
- `0x0300..=0x03FF`: Symmetric NAT port prediction ແລະ sweep punch signaling
- `0x0400..=0x04FF`: TCP simultaneous open coordination signaling
- `0x8000..=0xFFFF`: ຄວາມປະຕິບັດຂອງ app layer ທີ່ຢາກຈະຕັ້ງ control extension ດຽວ

```mermaid
sequenceDiagram
  participant A as node A (mpath-hio / simulation)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as node B

  A->>Ctl: ຊື່ງຕໍ່ control channel (SSH stdio / relay / direct connect)
  Ctl-->>B: ສ້າງ two-way reliable control channel
  Note over A,B: fallback path ready, ສາມາດໃຊ້ RelayLink zero-wait ຊື່ງ session

  par ກະບຽດໜຶ່ງ: ແປກ profile ແລະ role arbitration (0x0100)
    A->>B: PunchProfile (NatType, ບົດຖານ address, local_nonce)
    B->>A: PunchProfile (NatType, ບົດຖານ address, remote_nonce)
  end
  Note over A,B: ທັງສອງຂ້າງກະດານດ້ານເທື່ອດຽວກັນ ໃຊ້ local_nonce > remote_nonce stateless ເພື່ອ ເຮັດໃຫ້ anti-collision ມີແຖບ

  alt direct connection conditions met
    Note over A,B: ເລືອກ ສະເທັດ ຕາມ 9x9 NAT matrix (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate collaborative timing signaling
    B-->>A: PunchStrategy::respond ຕອບໂຕ້ ແລະ bind ທ້ອງຖິ່ນ socket
    A<-->B: ສາມາດ parallel probe ແລະ PunchPacket verification
    Note over A,B: zero fd switch ຄ້ານເລີ່ມ Vec<PunchedPath> ໄປ mpath-core ຫຼາຍເສັ້ນທາງ aggregation
  else symmetric wall blocking ຫຼື path timeout backoff
    Note over A,B: ເຂົ້າ backoff ແລະ blacklist protection, ຫຼຸດ RelayLink fallback path
  end
```

## ການອອກແບບ async ແລະ zero-copy

- ການສົ່ງຕໍ່ ownership ແບບ completion: `AsyncLink<B: OwnedBuf>` ຜ່ານ `send_to(dst, buf)` ແລະ `recv_from(buf)` ບຳລຸມ ownership ຂອງ buffer ກັບຄືນເສັ້ນທາງດຶ່ວ, ພ້ອມ `SlabPage` ແລະ `LocalSlabPool` ເພື່ອເຮັດໃຫ້ zero heap allocation ໃນສະຖິດທິບາວ, ໃນ Linux ຕັ້ງ `UDP_SEGMENT` batch ດ້ວຍອັດຕະໂນມັດ, ໃນ Windows ແລະ macOS ແລ້ມດຳເນີນການໄດ້ໂດຍບໍ່ມີຫຼັກ.
- ການແຍກ control plane ແລະ data plane: `ControlBootstrap` ແລະ `ControlChannel` ຕາງໜ້າສຳລັບ initial signaling ສ້າງເຊື່ອມຕໍ່ ແລະ ການແຈກຈ່າຍ message ໂດຍບໍ່ມີ coupling ເທົ່ານັ້ນ, ພ້ອມ SSH stdio, relay, transport ທີ່ຕັ້ງເອງ ຫຼື direct connect bootstrap.
- Punch ແບບ symmetric ທີ່ສາມາດປັບແກ້ໄດ້: `PunchStrategy<B, H>` ຝັງຫຼຸກ active side `initiate` ແລະ passive side `respond` ເປັນໜຶ່ງ, Cone, Sym (ເພີ່ມ EasyTier 84/25 socket array ແລະ full-cycle LCG port injection) ແລະ TCP simultaneous open ສະເທັດ ທັງໝົດ ເຂົ້າຮ່າງຖິ່ນ `mpath-punch`; `DualStackProfile` ເຮັດ concurrent race ໃນ public IPv4, public IPv6, overlay/LAN IPv4 (Tailscale / LAN) ແລະ overlay IPv6 ທັງ 4 ຈອງ ທີ່ເອກະໂຕ, ຈອງທຳອິດທີ່ເຮັດໃຫ້ສຳເລັດ ຈະສ້າງ session, ຈອງອື່ນໆ ໃຊ້ `HioMpPathAdder` ເຮັດ online hot aggregation; path MTU ໃຊ້ IPv4 `1340->1472 B` ແລະ IPv6/overlay `1200->1452 B` ເພື່ອ probe ແຍກກັນ, ພ້ອມ `dont_frag_ok` protection, `EMSGSIZE` zero RTT shrink upper bound ແລະ mixed flow blackhole detection ເພື່ອ downshift re-probe ຕາມຄວາມຕ້ອງການ.
- ຫຼາຍເສັ້ນທາງ async ທີ່ບໍ່ block ແລະ ການຄວບຄຸມ congestion ແຕ່ລະໂລຫິດ: ເສັ້ນທາງ blocking ແຕ່ລະເສັ້ນ ໂດຍ independent TX task ເຮັດ async drain, ຕັດ head-of-line blocking ຂອງເສັ້ນທາງຊ້າ; `StreamClass` ສະໝ່ຽກ high-throughput ແລະ on-demand flow ໃຫ້ `Highspeed` (latency gradient ແລະ random loss ແຍກກັນ, trTCM rate-limiting adaptive unlock re-probe), ສະໝ່ຽກ background sync flow ໃຫ້ `Smooth`, ແລະ ໃຊ້ ECF/BLEST heterogeneous RTT scheduling ເພື່ອລ່າງ public ແລະ low-latency tunnel ຮ່ວມໃຊ້ ເຮັດໃຫ້ reordering blocking; TCP sub-path ທີ່ declare `RELIABLE_STREAM` ຢ່າງ packet-level retransmission ແລະ secondary congestion control.

## ການເລືອກ network simulation ແລະ built-in framework

ການປຽບທຽບ network simulation ທີ່ມັກໃຊ້ໃນ Rust ດັ່ງນີ້:

| ລາຍການ                   | ແບບປະຕິບັດ                                                                | ເຊັ້ນທີ່ໃຊ້                                   | ຄວາມພ້ອມກັບ `hio` ແລະ transmission state machine                                                                                            |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | deterministic virtual clock ແລະ composable queues                         | UDP / QUIC protocol stack                     | ສິນຄວາມເຂົ້າໃຈໃກ້ທີ່ສຸດ, ແຕ່ບໍ່ native ພ້ອມ `AsyncLink<OwnedBuf>` ແລະ ຫຼາຍເສັ້ນທາງ NAT matrix                                               |
| `turmoil`                | intercept `tokio::net` ເພື່ອ inject latency ແລະ packet loss               | Tokio distributed service                     | binding `tokio`, ບໍ່ໃຊ້ໄດ້ກັບ sans-I/O ແລະ `hio`                                                                                            |
| `madsim`                 | replace Tokio runtime ແລະ hijack clock ແລະ random source                  | Tokio cluster deterministic testing           | ລັດໃຫມ່ `tokio` ຫຼາຍ, ເຮັດໃຫ້ມີ runtime coupling ຮ້າວ                                                                                       |
| `Linkem`                 | Linux `netns` ແລະ kernel `netem` virtual NIC                              | Linux ໂທດ binary black-box stress test        | ຕ້ອງການ Linux root privileges, ບໍ່ສາມາດ reproduce ລະດັບ millisecond ໃນ macOS ໄດ້                                                            |
| [mpath-sim](./mpath-sim) | deterministic discrete event clock, `LinkProfile` ແລະ 9-state virtual NAT | protocol core, punch machine ແລະ `hio` driver | zero external runtime dependency, ສາມາດ reproduce WAN packet loss, ISP token bucket rate limiting ແລະ NAT punching ລະດັບ millisecond ໃນ 10s |

simulation package ໃນ `Cargo.toml` ຕັ້ງ `publish = false`, ສິດຜົນຫມັກໃຫ້ reproduce ແລະ ແກ້ໄຂ offline ທີ່ [mpath-sim](./mpath-sim) ກ່ອນ, ຈາກນັ້ນ ເຮັດ multi-machine public ທຳລາຈິງ.

## ລາຍຊື່ໂມດູນ

workspace ມີ 17 ຂໍ້ມູນ high-cohesion, ຕັ້ງ zero `Arc` / `Mutex` / atomic variables ແລະ full `ihash` static gate ທັງໝົດ:

### ຫຼັກສີ່ງ interface ແລະ protocol layer

- [mpath-codec](./mpath-codec): binary codec, ນິຍາມ `Reader`, `Writer`, `Encode` ແລະ `Decode`.
- [mpath-link](./mpath-link): link address ແລະ capability bit model ທີ່ບໍ່ມີ runtime coupling, ນິຍາມ zero-copy async `AsyncLink<B: OwnedBuf>`.
- [mpath-ctl](./mpath-ctl): control plane ສ້າງເຊື່ອມຕໍ່ ແລະ signaling channel abstraction ທີ່ແຍກກັນ, ນິຍາມ `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` ແລະ domain-separated `ControlMsg`.
- [mpath-doh](./mpath-doh): multi-source RFC 8484 DoH resolver ທີ່ອີງໃສ່ `hio`, ມີ bootstrap IP whitelist ຂອງປະເທດ ແລະ ປະເທດໂດຍນອກ, hedging race ແລະ poisoning filter.
- [mpath-nat](./mpath-nat): 9-state `NatType` model, RFC 5389 STUN codec, `NatClassifier` ແລະ NAT-PMP (RFC 6886) / PCP (RFC 6887) stateless codec.
- [mpath-pubip](./mpath-pubip): dual-stack public IPv4 / IPv6 probing, overlay network (Tailscale/WireGuard) address ແຍກ track extraction, BT IPv6 Mainline DHT (BEP 32 / BEP 42) ແລະ university mirror cold start, cross-platform disconnection event listening ແລະ cross-core SPSC cache.
- [mpath-obfs](./mpath-obfs): ສະໜັບສະໜູນ ultra-fast `ihash` obfuscation header (20 bytes) ແລະ single-pass hardware `AES-128/256-GCM` / `AEGIS-128L` AEAD (32 bytes), ພ້ອມ `O(1)` session demultiplexing ແລະ `2048`-bit sliding window anti-replay.

### Congestion control, core, punching ແລະ runtime layer

- [mpath-cc](./mpath-cc): multi-policy static enum congestion control engine (`Congestion` ເພີ່ມ shared `CoreState`, ປົກກຸ້ມ `Highspeed`, `Smooth`, `Balanced`, `Fixed` ສະເທັດ ແລະ hot switch).
- [mpath-core](./mpath-core): pure sans-I/O ຫຼາຍເສັ້ນທາງ ARQ state machine, ສະໜັບສະໜູນ independent packet number space, `FlightRing` fixed-length ring in-flight tracking, sliding bitmap `RecvBitmap`, cross-path 64-bit `SNACK`, `ACK_FREQUENCY` frequency reduction, `SkipSeq` retirement, `RELIABLE_STREAM` bypass, micro-redundant tail packet cloning ແລະ `on_datagram_bytes` zero-copy receive path.
- [mpath-punch](./mpath-punch): dual-stack concurrent punching coordination ແລະ multi-policy implementation, ມີ `DualStackProfile`, `PunchCoordinator` ອ້ອມ ແລະ Cone UDP (`0x0200`), Symmetric NAT predictive sweep (`0x0300`), TCP simultaneous open (`0x0400`) ສະເທັດ.
- [mpath-hio](./mpath-hio): `hio`-based single-core zero-copy async runtime ແລະ transport carrier, ສະໜັບສະໜູນ `SlabPage`, `LocalSlabPool`, batch send/receive ແລະ `UDP_SEGMENT` / `ECN_ECT0` offload, 4-level bitmap `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` dynamic hot-add path ແລະ dead path slot reclamation ດ້ວຍ `MpShardHandle`.
- [mpath-boot](./mpath-boot): reusable dual-stack 4-channel punching, UDP racing, TCP simultaneous open, hot aggregation ແລະ roaming bootstrap layer, ສະໜັບສະໜູນໃຫ້ `msync` ແລະ `bbb` ແລະ ເຄື່ອງມື layer ອື່ນໆ ນຳໃຊ້ໄດ້ໂດຍກົງ.
- [mpath-ssh](./mpath-ssh): `hio`-native async SSHv2 control plane channel, ບໍ່ຕ້ອງ spawn external `ssh` process ກໍ່ສາມາດ transfer `ControlMsg` ຜ່ານ stdio.

### Application terminal, sync engine ແລະ simulation package

- [bbb-term](./bbb-term): terminal state machine ທີ່ບໍ່ມີ runtime dependency (VT parser, Screen grid diff calculation, ANSI incremental rendering ແລະ local speculative echo engine).
- [bbb](./bbb): cross-platform ຫຼາຍເສັ້ນທາງ weak-network interactive terminal ແລະ single-line command execution tool, ພ້ອມ `mpath-boot` all-channel punching, `bbb-term` predictive echo ແລະ seamless auto-reconnect.
- [msync](./msync): FastCDC-based chunking, range checksum comparison, zero RTT incremental direct push, `Rc<[ChunkMeta]>` ແລະ per-core SPSC `ComputePool`, adaptive `zstd` passthrough, SSH control bootstrap, OS random fixed multi-port pool ແລະ decoupled UDP/TCP concurrent ຫຼາຍເສັ້ນທາງ high-speed incremental sync engine.
- [mpath-sim](./mpath-sim): deterministic discrete event network simulation, ISP token bucket rate limiting, `ChannelData` reuse relay `RelayLink`, 9-state virtual NAT ແລະ end-to-end fault injection ແລະ NAT punching test package (`publish = false`).
