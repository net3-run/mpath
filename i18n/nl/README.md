# Multipadse multipoort transportarchitectuur

`mpath` is een standalone multipadse transportprotocolstack voor cross-platform nodes met hoge latentie, hoog packetverlies en beperkte rekenkracht, gebouwd op `hio` met een unified completion-/readiness-based asynchrone driver en zero-copy buffer pool, waarbij controlelaagverbinding, NAT-traversie port-hole, multipoort verzending/ontvangst en per-stream congestiebesturing zijn gedecoupleerd tot een set pluggable crates.

## Modulegrenzen en dependencietopologie

```mermaid
flowchart TD
  App["Bovenliggende applicaties of virtuele netwerken"] --> Boot["mpath-boot (dual-stack 4-kanaal port-hole, STUN, TCP simultaan open en multiplexing-bootstrap)"]
  Msync["msync (multipath incrementele synchroen engine en command line)"] --> Boot
  Bbb["bbb (cross-platform multipath zwak-netwerk terminal, lokale voorspelling en onzichtbare herverbinding)"] --> Boot
  Bbb --> BbbTerm["bbb-term (pure state-machine VT-parsing, differentieel synchroon en lokale voorspelling)"]
  Boot --> Hio["mpath-hio (hio zero-copy runtime, UDP/TCP carriers en assemblagelaag)"]
  Boot --> Obfs["mpath-obfs (ihash-gebaseerde stream-obfuscatie en O(1) sessie-demultiplexing)"]
  Boot --> Punch["mpath-punch (dual-stack port-hole strategieën, DualStackProfile en coördinator)"]
  Boot --> PubIp["mpath-pubip (dual-stack openbaar IP-detectie, BT IPv6 DHT en netwerkbewaking)"]
  Boot --> Ssh["mpath-ssh (native hio SSHv2 controlekanaal)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (multi-bron DoH-resolutie en vergiftingsfilter)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O multipath statemachine)"]
  Hio --> Ctl["mpath-ctl (controle-bootstrap en unified signaling)"]
  Hio --> Punch
  Hio --> Link["mpath-link (link-adres en AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion en multi-strategie statische enum)"]

  Sim["mpath-sim (publish=false discrete netwerksimulatie en relay-multiplexing)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Controlelaagcoördinatie en port-hole flow

`mpath-ctl` is alleen afhankelijk van `mpath-codec` en `thiserror`, en is niet gekoppeld aan NAT-classificatie, port-hole strategieën of datalaag. Verschillende signalen worden via een unified message envelope `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` in geïsoleerde routingruimte gecompartmenteerd:

- `0x0000..=0x00FF`: sessieinitialisatie en multipad metadatanegotiatie
- `0x0100..=0x01FF`: uitwisseling van port-hole capability profielen en bilaterale anti-collisie coördinatie
- `0x0200..=0x02FF`: Cone UDP multi-port coöperatieve port-hole signaling
- `0x0300..=0x03FF`: symmetrische NAT poortpredictie en sweep port-hole signaling
- `0x0400..=0x04FF`: TCP simultaan-open coördinatiesignaling
- `0x8000..=0xFFFF`: bovenliggende applicatie-afhankelijke controle-extensies

```mermaid
sequenceDiagram
  participant A as Node A (mpath-hio / simulatie)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Node B

  A->>Ctl: controlekanaal oprichten (SSH stdio / relay / direct)
  Ctl-->>B: bidirectionaal betrouwbare controlekanaal instellen
  Note over A,B: fallback-pad ready, sessie kan via RelayLink met nul-wachtijd worden opgezet

  par Fase 1: profiel-uitwisseling en rol-beslissing (0x0100)
    A->>B: PunchProfile (NatType, kandidaat-adressen, local_nonce)
    B->>A: PunchProfile (NatType, kandidaat-adressen, remote_nonce)
  end
  Note over A,B: wanneer beide tegelijk port-hole starten, wordt anti-collisie deadlock stateless gebroken via local_nonce > remote_nonce

  alt direct-verbinding voorwaarden voldaan
    Note over A,B: strategie selecteren via 9x9 NAT-matrix (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate gecoördineerde timing-signaling
    B-->>A: PunchStrategy::respond reageer en bind lokaal socket
    A<-->B: gelijktijdige probing op hetzelfde handle en PunchPacket-validatie
    Note over A,B: nul-fd-overgang handover Vec<PunchedPath> naar mpath-core multipath-aggregatie
  else symmetrische-muur blokkering of pad-timeout backoff
    Note over A,B: overgaan op backoff en blacklist-bescherming, RelayLink fallback-pad behouden
  end
```

## Asynchroon en zero-copy ontwerp

- Completion-based eigendomsoverdracht: `AsyncLink<B: OwnedBuf>` geeft via `send_to(dst, buf)` en `recv_from(buf)` buffer-eigendom op hetzelfde pad terug, en realiseert met `SlabPage` en `LocalSlabPool` steady-state nul-heapallocatie, activeert op Linux automatisch `UDP_SEGMENT` bulk, en draait naadloos op Windows en macOS.
- Controlelaag en datalaag gedecoupleerd: `ControlBootstrap` en `ControlChannel` zijn uitsluitend verantwoordelijk voor initiële signaling-verbinding en gedecoupleerde berichtdistributie, en passen zich aan SSH stdio, relay, aangepaste transport of directe bootstrap aan.
- Symmetrische pluggable port-hole: `PunchStrategy<B, H>` encapsuleert unified de actieve kant `initiate` en passieve kant `respond`; Cone, Sym (met EasyTier 84/25 socket-array en full-period LCG poort-spray) en TCP simultaan-open strategieën zijn allemaal geïntegreerd in `mpath-punch`; `DualStackProfile` competeert tegelijkertijd over vier onafhankelijke kanalen: openbaar IPv4, openbaar IPv6, overlay/intern IPv4 (Tailscale / LAN) en overlay IPv6; de eerste hit stelt direct een sessie op, overige kanalen worden online hot-aggregeerd via `HioMpPathAdder`; pad-MTU gebruikt IPv4 `1340->1472 B` en IPv6/overlay `1200->1452 B` families voor gedifferentieerd proeven, gecombineerd met `dont_frag_ok` bescherming, `EMSGSIZE` nul-RTT bovengrens-vernarrowing en mixed-stream blackhole-detectie voor on-demand downgrade herproeven.
- Asynchrone niet-blokkerende multipath en per-stream congestie-scheduling: elk geblokkeerd pad wordt door een onafhankelijke TX-tak asynchroon geleased, elimineert slow-path head-of-line blocking; `StreamClass` allocateert `Highspeed` (latentie-gradiente en willekeurig packetverlies gedecoupleerd, trTCM rate-limit adaptieve unlock herproeven) voor hoge doorvoer en on-demand streams, `Smooth` voor achtergrondsynchronisatiestromen, en gecombineerd met ECF/BLEST heterogene RTT-scheduling om te voorkomen dat openbaar en low-latency tunnel gemixt reordering blocking veroorzaken; TCP sub-paden met `RELIABLE_STREAM` overslaan packet-niveau retransmissie en secundaire congestiebesturing.

## Netwerksimulatiekeuze en ingebouwd framework

Vergelijking van veelgebruikte Rust netwerksimulatie-aanpakken:

| Aanpak                   | Werkingsmechanisme                                                          | Toegelaag                                          | Passende graad met `hio` en transportstatemachine                                                                                                                   |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | deterministische virtuele klok en composeerbare wachtrijen                  | UDP / QUIC protocolstack                           | dichtste benadering, maar niet native compatibel met `AsyncLink<OwnedBuf>` en multipath NAT-matrix                                                                  |
| `turmoil`                | `tokio::net` afvangen voor latentie- en packetverliesinjectie               | Tokio gedistribueerde services                     | gebonden aan `tokio`, niet geschikt voor sans-I/O en `hio`                                                                                                          |
| `madsim`                 | Tokio runtime vervangen en klok en willekeur bron gijzelen                  | Tokio cluster deterministische tests               | sterk gebonden aan `tokio`, introduceert zware runtime-coupling                                                                                                     |
| `Linkem`                 | Linux `netns` en kernel `netem` virtuele NIC                                | Linux echte binaire black-box stress test          | vereist Linux root-rechten, kan niet local op macOS milliseconde-niveau reproduceren                                                                                |
| [mpath-sim](./mpath-sim) | deterministische discrete event klok, `LinkProfile` en 9-state virtuele NAT | protocol-kernel, port-hole machine en `hio` driver | nul externe runtime-afhankelijkheden, ondersteunt milliseconde-niveau reproductie van WAN packetverlies, ISP token-bucket rate limiting en NAT port-hole binnen 10s |

Het simulatiepakket heeft in `Cargo.toml` `publish = false` ingesteld; problemen worden voorafgaand offline gereproduceerd en verholpen in [mpath-sim](./mpath-sim), gevolgd door multi-node openbaar-netwerk field-test.

## Moduleoverzicht

De workspace bevat 17 hoog-gecoherente pakketten, volledig met nul `Arc` / `Mutex` / atomaire variabelen en volledige `ihash` statische gate:

### Basisinterfaces en protocol laag

- [mpath-codec](./mpath-codec): binaire codec, definieert `Reader`, `Writer`, `Encode` en `Decode`.
- [mpath-link](./mpath-link): runtime-onafhankelijk link-adres en capability-bit model, definieert zero-copy asynchroon `AsyncLink<B: OwnedBuf>`.
- [mpath-ctl](./mpath-ctl): gedecoupleerde controlelaag-verbinding en signaling-kanaal abstractie, definieert `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` en domein-gepartimenteerde `ControlMsg`.
- [mpath-doh](./mpath-doh): `hio`-gebaseerde multi-bron RFC 8484 DoH-resolver, met ingebouwde nationale en internationale bootstrap IP-witlijst, hedged racing en vergiftingsfilter.
- [mpath-nat](./mpath-nat): 9-state `NatType` model, RFC 5389 STUN codec, `NatClassifier` en stateless NAT-PMP (RFC 6886) / PCP (RFC 6887) codec.
- [mpath-pubip](./mpath-pubip): dual-stack openbaar IPv4 / IPv6 detectie, overlay-netwerk (Tailscale/WireGuard) adres-lane extractie, BT IPv6 Mainline DHT (BEP 32 / BEP 42) en universitaire spiegel cold-start, cross-platform verbinding-verlies event-bewaking en cross-core SPSC cache.
- [mpath-obfs](./mpath-obfs): ondersteunt ultra-snel `ihash` obfuscatie-header (20 bytes) en single-pass hardware `AES-128/256-GCM` / `AEGIS-128L` AEAD (32 bytes), gecombineerd met `O(1)` sessie-demultiplexing en `2048`-bit sliding-window anti-replay.

### Congestiebesturing, kernel, port-hole en runtimestijl

- [mpath-cc](./mpath-cc): multi-strategie statische enum congestiebesturingsengine (`Congestion` bevordert gedeelde `CoreState`, omvat `Highspeed`, `Smooth`, `Balanced`, `Fixed` strategieën en hot-swapping).
- [mpath-core](./mpath-core): pure sans-I/O multipath ARQ statemachine, biedt onafhankelijke packetnummer-ruimte, `FlightRing` vastelengte-ring in-flight tracking, sliding bitmap `RecvBitmap`, cross-path 64-bit `SNACK`, `ACK_FREQUENCY` downclocking, `SkipSeq` retirement, `RELIABLE_STREAM` bypass, micro-redundante tail-packet kloning en `on_datagram_bytes` zero-copy ontvangstpad.
- [mpath-punch](./mpath-punch): dual-stack concurrente port-hole coördinatie en multi-strategie implementatie, met ingebouwde `DualStackProfile`, `PunchCoordinator` en Cone UDP (`0x0200`), symmetrische NAT predictie-sweep (`0x0300`), TCP simultaan-open (`0x0400`) strategieën.
- [mpath-hio](./mpath-hio): `hio`-gebaseerde single-core zero-copy asynchrone runtime en transport-carrier, biedt `SlabPage`, `LocalSlabPool`, batch verzending/ontvangst en `UDP_SEGMENT` / `ECN_ECT0` offload, 4-level bitmap `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` dynamische hot-add paden en dead-path slot hergebruik en `MpShardHandle`.
- [mpath-boot](./mpath-boot): herbruikbare dual-stack 4-kanaal port-hole, UDP racing, TCP simultaan-open, hot-convergentie en roaming bootstrap-laag, voor directe integratie door `msync`, `bbb` en andere bovenliggende tools.
- [mpath-ssh](./mpath-ssh): `hio`-native geïmplementeerde asynchrone SSHv2 controlelaag-kanaal, transporteert `ControlMsg` via stdio zonder een externe `ssh`-proces te spawnen.

### Applicatieterminal, synchroen motor en simulatiepakket

- [bbb-term](./bbb-term): runtime-onafhankelijke terminal statemachine (VT-parser, Screen-grid differentieel berekening, ANSI incrementeel rendering en lokale speculatieve echo-engine).
- [bbb](./bbb): cross-platform multipath zwak-netwerk interactieve terminal en single-line commando-executietool, gecombineerd met `mpath-boot` all-channel port-hole, `bbb-term` predictieve echo en naadloze automatische herverbinding.
- [msync](./msync): op FastCDC-chunking, range digest vergelijking, zero-RTT incrementele direct-push, `Rc<[ChunkMeta]>` en per-core SPSC `ComputePool` gebaseerde, adaptieve `zstd` pass-through, SSH controle-bootstrap, OS willekeurige vaste multi-port pool en gedecoupleerde UDP/TCP concurrentie multipath hoge-snelheid incrementele synchroen engine.
- [mpath-sim](./mpath-sim): deterministische discrete event netwerksimulatie, ISP token-bucket rate limiting, `ChannelData` relay-multiplex `RelayLink`, 9-state virtuele NAT en end-to-end fault injection en NAT port-hole testpakket (`publish = false`).
