# Flerveis og flerbærersending i overføringsarkitekturen

`mpath` er et selvstendig flerveis overføringsprotokollstakk designet for tværplattformknoder med høy forsinkelse, høyt pakketap og begrenset beregningskapasitet. Stakken bruker `hio`-basert fullføringsbasert/klarbasert samlet asynkron drivrutine og nullkopieringsbufferpuss, og avkobler kontrollplan-tilkobling, NAT-gjennomslag, flerbærersending/-mottak og per-stream tilstoppingstilkrytting i uttrekkbare crate-familier.

## Modulgrenser og avhengighetstopologi

```mermaid
flowchart TD
  App["Øverliggende applikasjon eller virtuelt nettverk"] --> Boot["mpath-boot (dobbeltstack, 4-kanals NAT-gjennomslag, STUN, samtidig TCP-åpning og gjenbruk-tilkobling)"]
  Msync["msync (flerveis inkrementell synkroniseringsmotor og kommandolinje)"] --> Boot
  Bbb["bbb (tværplattform flerveis lavbåndsterminal, lokal predikasjon og ubemerket gjenoppretting)"] --> Boot
  Bbb --> BbbTerm["bbb-term (ren statisk VT-parsning, differansesynkronisering og lokal predikasjon)"]
  Boot --> Hio["mpath-hio (hio nullkopieringstidspunkt, UDP/TCP-bærere og samlingssjikt)"]
  Boot --> Obfs["mpath-obfs (ihash-basert stream-skurering og O(1) sesjonsdemuliping)"]
  Boot --> Punch["mpath-punch (dobbeltstack NAT-gjennomslagstrategi, DualStackProfile og koordinator)"]
  Boot --> PubIp["mpath-pubip (dobbeltstack publikumsnett-utforsking, BT IPv6 DHT og nettverksovervåking)"]
  Boot --> Ssh["mpath-ssh (nativ hio SSHv2-kontrollkanal)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (multikilde DoH-oppløsning og forgiftingsfiltrering)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O flerveis statisk maskin)"]
  Hio --> Ctl["mpath-ctl (kontroll-tilkobling og samlet signalering)"]
  Hio --> Punch
  Hio --> Link["mpath-link (linkadresse og AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Tilstopping og multi-strategi statiske enumereringer)"]

  Sim["mpath-sim (publish=false diskret nettverksimulering og gjenbruk-rele)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Koordinering av kontrollsjiktet og NAT-gjennomslagsprosessen

`mpath-ctl` avhenger kun av `mpath-codec` og `thiserror`, og er ikke koblet til NAT-klassifisering, NAT-gjennomslagstrategier eller dataplan. Forskjellige signaleringstyper isoleres i adresserommet gjennom en samlet meldingskonvolutt `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }`:

- `0x0000..=0x00FF`: Sesjonsinisialisering og forhandling av flerveis metadata
- `0x0100..=0x01FF`: Utveksling av NAT-gjennomslagsegenskaper og tosidig kollisjonsforebygging
- `0x0200..=0x02FF`: Cone UDP multippor samordnet NAT-gjennomslagssignalering
- `0x0300..=0x03FF`: Symmetrisk NAT portprediksjon og frekvenssveip NAT-gjennomslagssignalering
- `0x0400..=0x04FF`: Samtidig TCP-åpningskoordineringssignalering
- `0x8000..=0xFFFF`: Egendefinerte kontrollutvidelser for øverliggende tjenester

```mermaid
sequenceDiagram
  participant A as Node A (mpath-hio / simulering)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Node B

  A->>Ctl: Etabler kontrollkanal (SSH stdio / rele / direkte)
  Ctl-->>B: Opprett tosidig pålitelig kontrollkanal
  Note over A,B: Backupsbane er klar, sesjon kan etableres via RelayLink uten ventetid

  par Fase 1: Egenskaputveksling og rollenedsettelse (0x0100)
    A->>B: PunchProfile (NatType, kandidatasadresser, local_nonce)
    B->>A: PunchProfile (NatType, kandidatasadresser, remote_nonce)
  end
  Note over A,B: Ved samtidig NAT-gjennomslag brytes kollisjonssituasjonen tilstandsfritt ved local_nonce > remote_nonce

  alt Direktevilkår oppfylt
    Note over A,B: Strategi velges etter 9x9 NAT-matrise (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate samordnet tidsignalering
    B-->>A: PunchStrategy::respond svarer og binder lokal sokk
    A<-->B: Samtidige utforskingssørg via samme håndtak og PunchPacket-verifisering
    Note over A,B: Null fd-skifter, overleverer Vec<PunchedPath> til mpath-core flerveisagregasjon
  else Symmetrisk veggblokkering eller tidsutløp med tilbaketrekking
    Note over A,B: Tiltrer til tilbaketrekking og svartelistevern, RelayLink-backupbane bevares
  end
```

## Asynkron og nullkopieringsdesign

- Fullføringsbasert eierskaps-overføring: `AsyncLink<B: OwnedBuf>` overleverer buffer-eierskap tilbake via `send_to(dst, buf)` og `recv_from(buf)`, kombinert med `SlabPage` og `LocalSlabPool` for null stabelallokering i steady state. På Linux aktiveres `UDP_SEGMENT` automatisk for samlet sending, mens på Windows og macOS kjører det sømløst.
- Avkobling mellom kontrollplan og dataplan: `ControlBootstrap` og `ControlChannel` er ansvarlig kun for initial signalering og koblingsfri meldingsfordeling, og tilpasser seg SSH stdio, rele, egendefinert overføring eller direkte tilkobling.
- Symmetrisk uttrekkbar NAT-gjennomslag: `PunchStrategy<B, H>` kapsler aktiv end `initiate` og passiv end `respond`. Cone, Sym (inkludert EasyTier 84/25 sokk-arrangement og fullsyklus LCG-portinjeksjon) og samtidig TCP-åpning er alle integrert i `mpath-punch`; `DualStackProfile` konkurrerer samtidige over fire uavhengige kanaler: publikums IPv4, publikums IPv6, overlay/intranett IPv4 (Tailscale / LAN) og overlay IPv6. Første treff etablerer sesjonen, øvrige kanaler gjenføyes online via `HioMpPathAdder`. Ledd-MTU bruker IPv4 `1340->1472 B` og IPv6/overlay `1200->1452 B` familiedistinksjon for utforskning, kombinert med `dont_frag_ok`-vern, `EMSGSIZE` null RTT nedre grense og blandet stream-svart hull-deteksjon for behovsbasert nedjustering og gjenutforskning.
- Asynkron, ikke-blokkerende flerveis og per-stream tilstoppingsscheduling: Hver blokkertbane drænes asynkront av uavhengig TX-oppdrag, noe som eliminerer langsomt-lane-hodeblokkering; `StreamClass` tildeler `Highspeed` (forsinkelsesgrad og tilfeldig pakketap avkoblet, trTCM ratelimits adaptivt oppnåes gjenutforskning) til høy-throughput og VOD-streams, `Smooth` til bakgrunnssynkroniseringsstreams, og kombineres med ECF/BLEST heterogen RTT-scheduling for å unngå at publikumsnett og lav-forsinkelses tuneller kjører blanded og utløser re-ordningsblokkering; TCP-underbaner deklarert som `RELIABLE_STREAM` hopper over pakkenivå-vidersending og sekundær tilstoppingstilkrytting.

## Valg av nettverksimuleringsramme og innebygd rammeverk

Følgende er en sammenligning av vanlige Rust-nettverksimuleringsløsninger:

| Løsning                  | Virkemekanisme                                                                    | Gjeldende sjikt                                       | Samsvar med `hio` og overføringsstatmaskin                                                                                                          |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Deterministisk virtuell klokke og sammensetbare køer                              | UDP / QUIC-protokollstakk                             | Mest tilnærmet konseptuelt, men støtter ikke `AsyncLink<OwnedBuf>` og flerveis NAT-matrise med native adaptivitet                                   |
| `turmoil`                | Intercepterer `tokio::net` for forsinkelse og pakketap                            | Tokio distribuerte tjenester                          | Bundet til `tokio`, ikke egnet for sans-I/O og `hio`                                                                                                |
| `madsim`                 | Erstattet Tokio-runtime med hacket klokke og tilfeldighetskilde                   | Tokio-klynge deterministisk testing                   | Sterkt bundet til `tokio`, introduserer tung runtime-kobling                                                                                        |
| `Linkem`                 | Linux `netns` og kernel `netem` virtuelle nettverkskort                           | Linux ekte binær svartbokspressetest                  | Avhenger av Linux root-tillatelse, kan ikke reprodusere i millisekund-nivå lokal på macOS                                                           |
| [mpath-sim](./mpath-sim) | Deterministisk diskret hendelsesklokke, `LinkProfile` og 9-tilstands virtuelt NAT | Protokollkjerne, NAT-gjennomslagsmaskin og `hio`-driv | Nul eksterne runtime-avhengigheter, støtter millisekund-nivå reproduksjon av WAN-pakketap, ISP-token-bucket ratelimit og NAT-gjennomslag innen 10 s |

Simuleringspakken har `publish = false` i `Cargo.toml`, problemer reporduseres og rettes prioritert offline i [mpath-sim](./mpath-sim), før flernode publikumsnett-aktuelltesting.

## Moduloversikt

Arbeidsrommet inneholder 17 tett-koblet pakker, med null `Arc` / `Mutex` / atomære variabler og full `ihash` statisk gateverifisering:

### Grunnleggende grensesnitt og protokollsjikt

- [mpath-codec](./mpath-codec): Binær kodek, definerer `Reader`, `Writer`, `Encode` og `Decode`.
- [mpath-link](./mpath-link): Runtime-fri linkadresse og evnesbit-modell, definerer nullkopiering async `AsyncLink<B: OwnedBuf>`.
- [mpath-ctl](./mpath-ctl): Avkoblet kontrollplan-tilkobling og signaleringstunnel-abstraksjon, definerer `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` og ferdigdelte `ControlMsg`.
- [mpath-doh](./mpath-doh): `hio`-basert multikilde RFC 8484 DoH-oppløser, innebygd global og lokal boot IP-hviteliste, hedge-race og forgiftingsfiltrering.
- [mpath-nat](./mpath-nat): 9-tilstands `NatType`-modell, RFC 5389 STUN kodek, `NatClassifier` og NAT-PMP (RFC 6886) / PCP (RFC 6887) tilstandsfri kodek.
- [mpath-pubip](./mpath-pubip): Dobbeltstack publikums IPv4 / IPv6 utforsking, overlay (Tailscale/WireGuard) adresse-uttrekk med separat spor, BT IPv6 Mainline DHT (BEP 32 / BEP 42) og universitets-speil-oppstart, tværplattform nedbruddshendelsesovervåking og tverrkjerne SPSC-bufre.
- [mpath-obfs](./mpath-obfs): Støtter ultra-rask `ihash` skureringsoverskrift (20 bytes) og enkel pass hardvare `AES-128/256-GCM` / `AEGIS-128L` AEAD (32 bytes), kombinert med `O(1)` sesjonsdemuliping og `2048`-bit glidende vindu re-spilling-vern.

### Tilstoppingstilkrytting, kjerne, NAT-gjennomslag og tidspunktssjikt

- [mpath-cc](./mpath-cc): Multi-strategi statisk enumerering tilstoppingstilkryttingsmotor (`Congestion` løftes til delt `CoreState`, dekker `Highspeed`, `Smooth`, `Balanced`, `Fixed` strategier og varmeskifting).
- [mpath-core](./mpath-core): Ren sans-I/O flerveis ARQ statmaskin, leverer uavhengig pakkenummersjikt, `FlightRing` fastlengde sirkulær i-gang-sporing, glidende bitmønstre `RecvBitmap`, tverrledd 64-bit `SNACK`, `ACK_FREQUENCY` nedjustering, `SkipSeq` pensjonering, `RELIABLE_STREAM` omgåelse, mikro-redundant sluttpakkoklon og `on_datagram_bytes` nullkopieringsmottakssti.
- [mpath-punch](./mpath-punch): Dobbeltstack samtidige NAT-gjennomslagskoordinering og multi-strategi implementering, innebygd `DualStackProfile`, `PunchCoordinator` samt Cone UDP (`0x0200`), symmetrisk NAT prediksjonssveip (`0x0300`), samtidig TCP-åpning (`0x0400`) strategier.
- [mpath-hio](./mpath-hio): `hio`-basert enkjern nullkopiering asynkron runtime og overføringsbærere, leverer `SlabPage`, `LocalSlabPool`, samlet sending/mottak og `UDP_SEGMENT` / `ECN_ECT0` avlastning, 4-nivå bitmønstre `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` dynamisk hot-add-baner og dødebane-slot rensing og `MpShardHandle`.
- [mpath-boot](./mpath-boot): Gjenbruksbar dobbeltstack 4-kanal NAT-gjennomslag, UDP-race, samtidig TCP-åpning, varm aggregasjon og roaming-tilkoblingssjikt, for `msync` og `bbb` og andre øverliggende verktøy direkte integrering.
- [mpath-ssh](./mpath-ssh): `hio`-nativt implementert asynkron SSHv2 kontrollkanal, uten å avlede eksterne `ssh`-prosesser kan transportere `ControlMsg` via standardstrøm.

### Applikasjons terminal, synkroniseringsmotor og simuleringspakker

- [bbb-term](./bbb-term): Runtime-fri terminal statmaskin (VT-parser, Screen-grid differanseberegnning, ANSI inkrementell rendring og lokal spekulativ ekkomaskin).
- [bbb](./bbb): Tværplattform flerveis lavbåndsterminal og en-linje kommandoutførende verktøy, kombinerer `mpath-boot` full-kanal NAT-gjennomslag, `bbb-term` prediktiv eko og sømløs automatisk gjenoppretting.
- [msync](./msync): Basert på FastCDC-blokking, områdesammendrag-sammenligning, null RTT inkrementell direkte push, `Rc<[ChunkMeta]>` og per-kjerne SPSC `ComputePool`, adaptiv `zstd` passthrough, SSH kontroll-tilkobling, OS-tilfeldig fast multippool og avkoblet UDP/TCP samtidig flerveis høyhastighets inkrementell synkroniseringsmotor.
- [mpath-sim](./mpath-sim): Deterministisk diskret hendelsesnettverksimulering, ISP token-bucket ratelimit, `ChannelData` gjenbruk rele `RelayLink`, 9-tilstands virtuelt NAT og ende-til-ende feilinjeksjon og NAT-gjennomslagstestpakke (`publish = false`).
