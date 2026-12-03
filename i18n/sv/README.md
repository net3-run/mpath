# Multi-path- och multi-carrier-överföringsarkitektur

`mpath` är en fristående multipath-överföringsprotokollstack, utformad för plattformsoberoende noder med hög latens, hög paketförlust och begränsad beräkningskapacitet. Genom `hio` används en enhetlig asynkron drivrutin med färdig/skicklig modell och nollkopieringsbuffertpool, där kontrollplansanslutning, NAT-holpunching, multi-carriersändning/-mottagning samt strömvis trängselkontroll är avkopplade till en uttagbar crate-familj.

## Modulgränser och beroendetopologi

```mermaid
flowchart TD
  App["Övre lager eller virtuella nätverk"] --> Boot["mpath-boot (dual-stack 4-kanal holpunching, STUN, TCP simultanöppning och återanvändningsbootstrapping)"]
  Msync["msync (multipath-incrementell synkroniseringsmotor och kommandorad)"] --> Boot
  Bbb["bbb (plattformsoberoende multipath-svagnätverksterminal, lokal förutsägning och sömlös omkoppling)"] --> Boot
  Bbb --> BbbTerm["bbb-term (ren statmaskin VT-tolkning, differenssynkronisering och lokal förutsägning)"]
  Boot --> Hio["mpath-hio (hio nollkopierings-runtime, UDP/TCP carrier och assembleringslager)"]
  Boot --> Obfs["mpath-obfs (ihash-baserad strömförvirring och O(1) sessionsdemultiplexering)"]
  Boot --> Punch["mpath-punch (dual-stack holpunchstrategi, DualStackProfile och koordinator)"]
  Boot --> PubIp["mpath-pubip (dual-stack publika nätverksdetektering, BT IPv6 DHT och nätverksovervakning)"]
  Boot --> Ssh["mpath-ssh (inbyggt hio SSHv2 kontrollkanal)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (multi-källs DoH-uppslaging och förgiftningsskyddsfilter)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O multipath statmaskin)"]
  Hio --> Ctl["mpath-ctl (kontrollbootstrapping och enhetlig signalering)"]
  Hio --> Punch
  Hio --> Link["mpath-link (länksadresser och AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion och multipolicy statisk enumeration)"]

  Sim["mpath-sim (publish=false diskret nätverksimulation och återanvändningsrelé)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Kontrollplanskoordinering och holpunchingsflöde

`mpath-ctl` är endast beroende av `mpath-codec` och `thiserror`, utan koppling till NAT-klassificering, holpunchstrategi eller dataplan. Signaleringar routas isolerat via enhetlig meddelandeinnehåll `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }`:

- `0x0000..=0x00FF`: sessionsinitiering och multipath-metadataförhandling
- `0x0100..=0x01FF`: holpunchförmågeprofilutbyte och dual-end kollisionsskyddskoordinering
- `0x0200..=0x02FF`: Cone UDP multiport holpunchsignalering
- `0x0300..=0x03FF`: symmetrisk NAT portförutsägning och frekvenssvep holpunchsignalering
- `0x0400..=0x04FF`: TCP simultanöppningskoordineringssignalering
- `0x8000..=0xFFFF`: övre lagers anpassad kontrollutökning

```mermaid
sequenceDiagram
  participant A as Nod A (mpath-hio / simulation)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Nod B

  A->>Ctl: Ans lutning kontrollkanal (SSH stdio / relé / direkt)
  Ctl-->>B: Etablera bidirektionell tillförlitlig kontrollkanal
  Note over A,B: Säkerhetsnettkanal redo, session kan etableras via RelayLink med noll väntetid

  par Fas 1: Profilutbyte och rollbestämning (0x0100)
    A->>B: PunchProfile (NatType, kandidatsadresser, local_nonce)
    B->>A: PunchProfile (NatType, kandidatsadresser, remote_nonce)
  end
  Note over A,B: När båda inleder holpunching samtidigt bryts kollisionstillståndet tillståndsfritt via local_nonce > remote_nonce

  alt Direktanslutningsvillkor uppfyllt
    Note over A,B: Strategi väljs enligt 9x9 NAT-matris (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate samordnad tidssignalering
    B-->>A: PunchStrategy::respond svara och binda lokal socket
    A<-->B: Konkurrerande utforskning på samma handtag och PunchPacket-verifiering
    Note over A,B: Noll fd-bytning, överför Vec<PunchedPath> till mpath-core för multipath-aggregering
  else Symmetrisk väggblockering eller tidsgränsåtgång
    Note over A,B: Gå i backoff- och svartlistskydd, RelayLink säkringsväg bevaras
  end
```

## Asynkron och nollkopieringsdesign

- Slutstyrd äganderättsoverföring: `AsyncLink<B: OwnedBuf>` återger buffertäganderätt via `send_to(dst, buf)` och `recv_from(buf)`, kombinerat med `SlabPage` och `LocalSlabPool` för stabil noll heap-allokering. På Linux aktiveras `UDP_SEGMENT` satsvis, på Windows och macOS körs sömlöst.
- Kontrollplan och dataplan avkopplade: `ControlBootstrap` och `ControlChannel` hanterar enbart initial signaleringsanslutning och kopplingfri meddelandesspridning, anpassad för SSH stdio, relé, anpassad transport eller direktbootstrapping.
- Symmetrisk uttagbar holpunching: `PunchStrategy<B, H>` kapslar in aktiv `initiate` och passiv `respond`. Cone, Sym (med EasyTier 84/25 socket-arrayer och fullcykel LCG portinjektion) samt TCP simultanöppning ingår alla i `mpath-punch`; `DualStackProfile` konkuurrerar parallellt över fyra oberoende kanaler – publika IPv4, publika IPv6, overlay/inre IPv4 (Tailscale / LAN) och overlay IPv6. Första träff etablerar sessionen, övriga kanaler aggregeras online via `HioMpPathAdder`. Vägs MTU utforskas med IPv4 `1340->1472 B` och IPv6/overlay `1200->1452 B` familjskälv, kombinerat med `dont_frag_ok` skydd, `EMSGSIZE` noll RTT-neskapning och hybridströms svärt hål detektering för dynamisk nedgradering och omutforskning.
- Asynkron blockeringsfri multipath och strömvis trängselkedjering: Varje blockerande path dräneras asynkront av oberoende TX-uppgift, eliminerar långsam-paths head-of-line blockering; `StreamClass` tilldelar `Highspeed` (latensgrad och slumpmässig paketförlust avkopplade, trTCM hastspeedanpassad återutforskning) till höghastighets- och VOD-strömar, `Smooth` till bakgrundssynkroniseringsströmar, kombinerat med ECF/BLEST heterogen RTT-urval för att undvika att publika nätverk och låglatens tunnlar blandas och utlöser oordningsskador; TCP-underpath som deklarerar `RELIABLE_STREAM` hoppar över paketnivå återinsändning och sekundär trängselkontroll.

## Nätverksimuleringsval och inbyggt ramverk

Jämförelse vanliga Rust-nätverksimuleringslösningar:

| Lösning                  | Verkningsmekanism                                                                 | Tillämpningsnivå                              | Kompatibilitet med `hio` och överföringsstatmaskin                                                                                                       |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Deterministisk virtuell klocka och kombinerbara köer                              | UDP / QUIC protokollstack                     | Närmaste konceptuellt, men ej inbyggt anpassat för `AsyncLink<OwnedBuf>` och multipath NAT-matris                                                        |
| `turmoil`                | Interceptorar `tokio::net` och injicera latens och paketförlust                   | Tokio distribuerade tjänster                  | Bunden till `tokio`, ej lämplig för sans-I/O och `hio`                                                                                                   |
| `madsim`                 | Ersätter Tokio-runtime och kapar klocka och slumpkälla                            | Tokio cluster deterministiska tester          | Starkt bunden till `tokio`, introducerar tungt runtime-beroende                                                                                          |
| `Linkem`                 | Linux `netns` och kernel `netem` virtuella nätverkskort                           | Linux realbinär blackbox belästringstest      | Kräver Linux root-privilegier, kan inte reproduseras lokalt på macOS med millisekundprecission                                                           |
| [mpath-sim](./mpath-sim) | Deterministisk diskret händelsklocka, `LinkProfile` och 9-tillstånds virtuell NAT | Protokollkärna, holpuncha och `hio` drivrutin | Noll externa runtime-beroenden, stöder millisekundreproduktion av WAN-paketförlust, ISP token bucket bandbreddsbegränsning och NAT-holpunching inom 10 s |

Simuleringspaketet har `publish = false` i `Cargo.toml`. Problem återskapas och åtgärdas i första hand offline i [mpath-sim](./mpath-sim) innan multinode publika nätverkstester genomförs.

## Modullista

Arbetsområdet innehåller 17 starkt sammanhållna paket med heltid aktiverad noll `Arc` / `Mutex` / atomära variabler samt fullständig `ihash` statisk portvakterskapning:

### Basgränssnitt och protokollplan

- [mpath-codec](./mpath-codec): Binär kodare/diekodare, definierar `Reader`, `Writer`, `Encode` och `Decode`.
- [mpath-link](./mpath-link): Runtime-oberoende länksadress- och förmågasbitsmodell, definierar nollkopieringsasynkron `AsyncLink<B: OwnedBuf>`.
- [mpath-ctl](./mpath-ctl): Avkopplad kontrollplansanslutning och signaleringskanalabstraktion, definierar `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` och domänseparerad `ControlMsg`.
- [mpath-doh](./mpath-doh): `hio`-baserad multi-källs RFC 8484 DoH-uppslagsmotor, med inbyggda in- och utländska bootstrapping IP-vitalistor, hedge-racing och förgiftningsfilter.
- [mpath-nat](./mpath-nat): 9-tillstånds `NatType`-modell, RFC 5389 STUN kodning/diekodning, `NatClassifier` samt NAT-PMP (RFC 6886) / PCP (RFC 6887) tillståndsfri kodning/diekodning.
- [mpath-pubip](./mpath-pubip): Dual-stack publika IPv4 / IPv6 detektering, overlaynätverk (Tailscale/WireGuard) adresspartitionering, BT IPv6 Mainline DHT (BEP 32 / BEP 42) och universitetsmirror kallstart, plattformsoberoende avbrottshändelseövervakning samt cross-kärna SPSC-cache.
- [mpath-obfs](./mpath-obfs): Stöder extremt snabb `ihash`-förvirringshuvud (20 byte) och enpass hardware `AES-128/256-GCM` / `AEGIS-128L` AEAD (32 byte), kombinerat med `O(1)` sessionsdemultiplexering och `2048`-bitars rullfönster mot uppspelningsskydd.

### Trängselkontroll, kärna, holpunching och runtimeplan

- [mpath-cc](./mpath-cc): Multipolicy statisk enumeration trängselkontrollmotor (`Congestion` höjer delad `CoreState`, täcker `Highspeed`, `Smooth`, `Balanced`, `Fixed` strategier samt hotskiftning).
- [mpath-core](./mpath-core): Ren sans-I/O multipath ARQ statmaskin, tillhandahåller oberoende paketrums, `FlightRing` fastlängd cirkulär i-utgivning spårning, rullande bitmapp `RecvBitmap`, cross-path 64-bitars `SNACK`, `ACK_FREQUENCY` frekvensreducering, `SkipSeq` pensionering, `RELIABLE_STREAM` bypass, mikröndantän slutpacketskoping och `on_datagram_bytes` nollkopieringsmottagningsväg.
- [mpath-punch](./mpath-punch): Dual-stack parallell holpunchkoordination och multipolicyimplementation, med inbyggd `DualStackProfile`, `PunchCoordinator` samt Cone UDP (`0x0200`), symmetrisk NAT förutsägelse frekvenssvep (`0x0300`), TCP simultanöppning (`0x0400`) strategier.
- [mpath-hio](./mpath-hio): `hio`-baserad enkelkärna nollkopieringsasynkron runtime och överföringscarrier, tillhandahåller `SlabPage`, `LocalSlabPool`, satsvis sänd/mottag och `UDP_SEGMENT` / `ECN_ECT0` offload, 4-nivå bitmapp `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` dynamisk hoptilläggsvägar samt död-vägs slot återvinning och `MpShardHandle`.
- [mpath-boot](./mpath-boot): Återanvändbar dual-stack 4-kanal holpunching, UDP-racing, TCP simultanöppning, hotsammanfogning och roamingsbootstrapping-lager, direkt anslutbart för `msync` och `bbb` samt andra övre lagers verktyg.
- [mpath-ssh](./mpath-ssh): `hio`-inbyggd asynkron SSHv2 kontrollplanskanal, kan transportera `ControlMsg` via standardflöden utan att generera externa `ssh`-processer.

### Applikationsterminaler, synkroniseringsmotorer och simuleringspaket

- [bbb-term](./bbb-term): Runtime-oberoende terminal statmaskin (VT-tolkare, Screen-rutnät differensberäkning, ANSI inkrementell rendering och lokal spekulativ ekomotor).
- [bbb](./bbb): Plattformsoberoende multipath svagnätverksterminal och enradssköjare, kombinerar `mpath-boot` fullkanal holpunching, `bbb-term` förutsägande ekning och sömlös automatisk omkoppling.
- [msync](./msync): FastCDC-baserad chunkning, intervallresuméjämförelse, noll RTT inkrementell direktpush, `Rc<[ChunkMeta]>` och per-kärna SPSC `ComputePool`, adaptiv `zstd` throughput, SSH kontrollbootstrapping, operativsystemslipade fasta multiportpooler samt avkopplad UDP/TCP-parallelism – multipath hastighetsinkrementellsynkroniseringsmotor.
- [mpath-sim](./mpath-sim): Deterministisk diskret händelsnätverksimulation, ISP token bucket bandbreddsbegränsning, `ChannelData` återanvändningsrelé `RelayLink`, 9-tillstånds virtuell NAT samt end-to-end felinjektion och NAT-holpunching testpaket (`publish = false`).
