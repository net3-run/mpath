# Multipath-multi-carrier transportarkitektur

`mpath` er en uafhængig multipath-transportprotokollstak rettet mod tværgående platform-noder med høj latens, høj pakketab og lav beregningskapacitet. Den anvender `hio`s færdiggørelses- og beredskabsbaserede enhedlige asynkrone driver samt nul-copy bufferpool og decoupler kontrolplan-forbindingsoprettelse, NAT-igennemtrængning og holepunching, multi-carrier send/modtag og strømbaseret tilstopningskontrol i en udbarbar crate-familie.

## Modulgrænser og dependens-topologi

```mermaid
flowchart TD
  App["Øverliggende applikation eller virtuelt netværk"] --> Boot["mpath-boot (dobbeltstack 4-kanal holepunching, STUN, TCP-samtidig åbning og multiplexing-bootstrapping)"]
  Msync["msync (multipath inkrementel synkroniseringsmotor og kommandolinje)"] --> Boot
  Bbb["bbb (tværgående platform multipath svag-netværk-terminal, lokal forudsigelse og ubemærket genforbindelse)"] --> Boot
  Bbb --> BbbTerm["bbb-term (ren statemachine VT-parsing, diff-synkronisering og lokal forudsigelse)"]
  Boot --> Hio["mpath-hio (hio nul-copy runtime, UDP/TCP-carrier og samlingsskiklag)"]
  Boot --> Obfs["mpath-obfs (ihash-baseret strømfølsomhed og O(1) session-demultiplexing)"]
  Boot --> Punch["mpath-punch (dobbeltstack holepunching-strategi, DualStackProfile og koordinator)"]
  Boot --> PubIp["mpath-pubip (dobbeltstack offentligt netværk-detektion, BT IPv6 DHT og netværksmonitorering)"]
  Boot --> Ssh["mpath-ssh (nativ hio SSHv2 kontrolkanal)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (multi-kilde DoH-nauløsning og anti-empoisoning-filtrering)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O multipath statemachine)"]
  Hio --> Ctl["mpath-ctl (kontrol-bootstrapping og enhedlig signalering)"]
  Hio --> Punch
  Hio --> Link["mpath-link (linkadresse og AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion og multi-strategi statisk enum)"]

  Sim["mpath-sim (publish=false diskret netværkssimulering og genbrugt relay)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Kontrolplan-koordination og holepunching-flow

`mpath-ctl` har udelukkende `mpath-codec` og `thiserror` som dependenser og er ikke koblet til NAT-klassificering, holepunching-strategier eller dataplan. Alle signaleringstyper isoleres i et enhedligt besked-enveloppe `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }`, der segmenterer routing-rummet:

- `0x0000..=0x00FF`: Session-initiering og multipath metadata-forhandling
- `0x0100..=0x01FF`: Udveksling af holepunching-førmåelsesprofiler og bilaterale collision prevention-koordination
- `0x0200..=0x02FF`: Cone UDP multi-port samarbejdende holepunching-signalering
- `0x0300..=0x03FF`: Symmetrisk NAT port-forudsigelse og frekvenssvepende holepunching-signalering
- `0x0400..=0x04FF`: TCP-samtidig åbning koordinationssignalering
- `0x8000..=0xFFFF`: Øverliggende forretningsmæssige brugerdefinerede kontrol-udvidelser

```mermaid
sequenceDiagram
  participant A as Node A (mpath-hio / simulering)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Node B

  A->>Ctl: Oprette kontrolkanal (SSH stdio / relay / direkte forbindelse)
  Ctl-->>B: Etabler tovejs pålidelig kontrolkanal
  Note over A,B: Fald-back-kanal beredskabsklar, session kan oprettes via RelayLink med nul forsinkelse

  par Fase 1: Profiludveksling og rolleafgørelse (0x0100)
    A->>B: PunchProfile (NatType, kandidatadresser, local_nonce)
    B->>A: PunchProfile (NatType, kandidatadresser, remote_nonce)
  end
  Note over A,B: Ved samtidige holepunching-initieringer af begge parter brydes collision prevention-stalemate stateless ifølge local_nonce > remote_nonce

  alt Direkte forbindelsesbetingelser opfyldt
    Note over A,B: Strategi vælges ud fra 9x9 NAT-matrix (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate samarbejdende tidsmæssig signalering
    B-->>A: PunchStrategy::respond svar og binding af lokal sokkel
    A<-->B: Samtidige probes på samme handle og PunchPacket-verifikation
    Note over A,B: Nul fd-skift overdrages som Vec<PunchedPath> til mpath-core multipath-aggregering
  else Symmetrisk væg-blokering eller path-timeout backoff
    Note over A,B: Overgår til backoff og sortlist-beskyttelse, RelayLink holdes som fald-back-kanal
  end
```

## Asynkron og nul-copy design

- Færdiggørelsesbaseret ejendomsretsoverdragelse: `AsyncLink<B: OwnedBuf>` returnerer bufferejendomsret ad den samme vej via `send_to(dst, buf)` og `recv_from(buf)`, hvormed `SlabPage` og `LocalSlabPool` opnår nul heap-allokering i steady state. På Linux aktiveres `UDP_SEGMENT` bulk automatisk, mens Windows og macOS kører sømløst.
- Kontrolplan og dataplan decoupled: `ControlBootstrap` og `ControlChannel` håndterer udelukkende initial signalering-forbindingsoprettelse og uafhængig beskeddistribution, og tilpasser sig SSH stdio, relay, brugerdefineret transport eller direkte forbindings-bootstrapping.
- Symmetrisk udbarbar holepunching: `PunchStrategy<B, H>` kapsler aktiv side `initiate` og passiv side `respond` i en enhedlig grænseflade. Cone-, Sym- (inkl. EasyTier 84/25 socket-array og full-cycle LCG port-spray) samt TCP-samtidig åbning-strategier er alle konsolideret i `mpath-punch`. `DualStackProfile` konkurrerer samtidigt på fire uafhængige kanaler: offentligt IPv4, offentligt IPv6, overlay/LAN IPv4 (Tailscale / LAN) og overlay IPv6. Første hit etablerer sessionen, og resterende kanaler aggregeres online via `HioMpPathAdder`. Path-MTU udsondes med IPv4 `1340->1472 B` og IPv6/overlay `1200->1452 B` familiediskrimination, kombineret med `dont_frag_ok`-beskyttelse, `EMSGSIZE` nul-RTT indsnævring af øvre grænse og blanded strøm black hole-detektion for on-demand nedgradering og gen-udforskning.
- Asynkron ikke-blokerende multipath og strømbaseret tilstopningsskema: Hver blokerende path drænes asynkront af en uafhængig TX-opgave, hvilket eliminerer head-of-line blocking på langsomme paths. `StreamClass` tildeler `Highspeed` (latens-gradient og tilfældigt pakketab decoupled, trTCM rate-limit adaptivt unlock gen-udforskning) til høj-throughput og on-demand-strømme samt `Smooth` til baggrundssynkroniseringsstrømme. I kombination med ECF/BLEST heterogen RTT-scheduling undgås re-order blocking ved blanding af offentligt netværk og lav-latens tunneller. TCP-underpaths med `RELIABLE_STREAM`-erklæring springer pakke-niveau retransmission og sekundær tilstopningskontrol over.

## Netværkssimulering-udvalg og indbygget rammeværk

Sammenligning af almindelige Rust-netværkssimuleringsspor:

| Sporb                    | Driftsmekanisme                                                               | Appliceret lag                                      | Kompatibilitet med `hio` og transport-statemachine                                                                                                             |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Deterministisk virtuelt ur og sammensætbare køer                              | UDP / QUIC protokollstak                            | Tankemæssigt tættest, men understøtter ikke `AsyncLink<OwnedBuf>` og multipath NAT-matrix native                                                               |
| `turmoil`                | Interceptorer `tokio::net` for latens- og pakketab-injektion                  | Tokio distribuerede tjenester                       | Bound til `tokio`, anvendes ikke til sans-I/O og `hio`                                                                                                         |
| `madsim`                 | Udskifter Tokio runtime og hijacker ur samt tilfældighedskilde                | Tokio cluster deterministiske tests                 | Hårdt bound til `tokio`, introducerer tung runtime-kobling                                                                                                     |
| `Linkem`                 | Linux `netns` og kernel `netem` virtuelle netkort                             | Linux virkelige binære black-box belastningstest    | Kræver Linux root-adgang, kan ikke reproduceres millisekund-præcist lokalt på macOS                                                                            |
| [mpath-sim](./mpath-sim) | Deterministisk diskret hændelsesur, `LinkProfile` og 9-tilstands virtuelt NAT | Protokol-kernel, holepunching-motor og `hio`-driver | Nul eksterne runtime-dependenser, understøtter millisekund-præcis replikation af WAN-pakketaf, ISP token bucket-begrænsning og NAT holepunching inden for 10 s |

Simuleringspakken konfigureres med `publish = false` i `Cargo.toml`. Problemer replikeres og repareres først offline i [mpath-sim](./mpath-sim), hvorefter fler-node offentligt netværk-feltests udføres.

## Moduliste

Arbejdsområde indeholder 17 højt kohæsive pakker, fuldt aktiveret nul `Arc` / `Mutex` / atomvariabler og full `ihash` statisk gate:

### Basisinterfacer og protokollag

- [mpath-codec](./mpath-codec): Binær encoder/decoder, definerer `Reader`, `Writer`, `Encode` og `Decode`.
- [mpath-link](./mpath-link): Runtime-ufølsomt linkadresse- og evnebit-model, definerer nul-copy asynkron `AsyncLink<B: OwnedBuf>`.
- [mpath-ctl](./mpath-ctl): Decoupled kontrolplan-forbindingsoprettelse og signalering-kanal-abstraktion, definerer `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` og domænespecificeret `ControlMsg`.
- [mpath-doh](./mpath-doh): `hio`-baseret multi-kilde RFC 8484 DoH-resolver, indbygget intern/extern bootstrapping IP-whitelist, hedge-race og empisoning-filtrering.
- [mpath-nat](./mpath-nat): 9-tilstands `NatType`-model, RFC 5389 STUN-encoder/decoder, `NatClassifier` samt stateless NAT-PMP (RFC 6886) / PCP (RFC 6887) encoder/decoder.
- [mpath-pubip](./mpath-pubip): Dobbeltstack offentligt IPv4 / IPv6-detektering, overlay-netværk (Tailscale/WireGuard) adresse-sporet ekstraktion, BT IPv6 Mainline DHT (BEP 32 / BEP 42) og universitets-spejl cold start, tværgående platform disconnect-begivenhedsmonitoring samt cross-core SPSC-cache.
- [mpath-obfs](./mpath-obfs): Understøtter ultra-hurtig `ihash`-obfs-header (20 bytes) og single-pass hardware `AES-128/256-GCM` / `AEGIS-128L` AEAD (32 bytes), kombineret med `O(1)` session-demultiplexing og `2048`-bit glidende vindue anti-replay.

### Tilstopningskontrol, kernel, holepunching og runtime-lag

- [mpath-cc](./mpath-cc): Multi-strategi statisk enum tilstopningskontrole motor (`Congestion` forfremmer delt `CoreState`, dækker `Highspeed`, `Smooth`, `Balanced`, `Fixed` strategier samt hot-swap).
- [mpath-core](./mpath-core): Ren sans-I/O multipath ARQ-statemachine, tilbyder uafhængigt pakkenummersrum, `FlightRing` fastlængde cirkulær in-flight-tracking, glidende bitmap `RecvBitmap`, cross-path 64-bit `SNACK`, `ACK_FREQUENCY` nedfald, `SkipSeq` pensionering, `RELIABLE_STREAM` bypass, mikrøundantail-pakke-klon og `on_datagram_bytes` nul-copy modtagelsesvej.
- [mpath-punch](./mpath-punch): Dobbeltstack samtidige holepunching-koordination og multi-strategi implementation, indbygget `DualStackProfile`, `PunchCoordinator` samt Cone UDP (`0x0200`), symmetrisk NAT forudsigelses-svep (`0x0300`) og TCP-samtidig åbning (`0x0400`) strategier.
- [mpath-hio](./mpath-hio): `hio`-baseret single-core nul-copy asynkron runtime og transport-carrier, tilbyder `SlabPage`, `LocalSlabPool`, bulk send/modtag med `UDP_SEGMENT` / `ECN_ECT0` offload, 4-niveau bitmap `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` dynamisk hot-tilføjelse af paths samt død-path slot-genindvinding og `MpShardHandle`.
- [mpath-boot](./mpath-boot): Genbrugelig dobbeltstack 4-kanal holepunching, UDP-race, TCP-samtidig åbning, hot-aggregering og roaming-bootstrapping lag, direkte integreret af øverliggende værktøjer som `msync` og `bbb`.
- [mpath-ssh](./mpath-ssh): `hio`-nativ implementation af asynkron SSHv2 kontrolplan-kanal, overfører `ControlMsg` via standard streams uden at skulle forgyde eksterne `ssh`-processer.

### Applikationsterminaler, synkroniseringsmotor og simuleringsspakke

- [bbb-term](./bbb-term): Runtime-ufølsomt terminal-statemachine (VT-parser, Screen grid diff-beregning, ANSI inkrementel rendering og lokal spekulativ echo-motor).
- [bbb](./bbb): Tværgående platform multipath svag-netværk interaktiv terminal og single-line kommandoeffektværktøj, kombinerer `mpath-boot` full-kanal holepunching, `bbb-term` forudsigelses-echo og sømløs automatisk genforbindelse.
- [msync](./msync): FastCDC-baseret chunking, range digest-sammenligning, nul-RTT inkrementel direct push, `Rc<[ChunkMeta]>` og per-core SPSC `ComputePool`, adaptiv `zstd` passthrough, SSH kontrol-bootstrapping, OS-tilfældig fastlåst multi-port pool samt decoupled UDP/TCP concurrency multipath højhastigheds inkrementel synkroniseringsmotor.
- [mpath-sim](./mpath-sim): Deterministisk diskret hændelses-baseret netværkssimulering, ISP token bucket-begrænsning, `ChannelData` genbrugt relay `RelayLink`, 9-tilstands virtuelt NAT samt end-to-end fejl-injektion og NAT holepunching-testspakke (`publish = false`).
