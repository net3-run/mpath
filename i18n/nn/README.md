# Flergate-, flermediums transportsarkitektur

`mpath` er ein uavhengig flergate-, flerdistribusjonsmiddelbasert transportsarkitektur for plattformtversknutar med høg forseinking, høg pakketap og avgrensa reknerekraft, som nyttar `hio`-basert fullførings-/klarbasert samla asynkront driv og kopifri bufer, og løysar styreplanets tilkoblingsoppretting, NAT-holing, flerdistribusjonsmiddelforsending og -mottak samt strømbasert tetteleggingskontroll i ein utbytbar crate-familie.

## Modulgrønsjer og avhengigheitstopologi

```mermaid
flowchart TD
  App["Øvringre aplikasjon eller virtuelt nettverk"] --> Boot["mpath-boot (dobbeltstack, 4 kanalar for holing, STUN, samtidig TCP-åpning og gjenbruksguide)"]
  Msync["msync (flergateinkrementalsynkroniseringsmotor og kommandolinje)"] --> Boot
  Bbb["bbb (plattformtversflergate-svakt nettverksterminal, lokal forutsiging og usynleg gjenkopling)"] --> Boot
  Bbb --> BbbTerm["bbb-term (rent statisk VT-interpretasjon, differansesynkronisering og lokal forutsiging)"]
  Boot --> Hio["mpath-hio (hio kopifri køyringsmiljø, UDP/TCP distribusjonsmiddel og monteringslager)"]
  Boot --> Obfs["mpath-obfs (ihash-basert strømblanding og O(1) sessjonsdemultiplexing)"]
  Boot --> Punch["mpath-punch (dobbeltstack holingstrategi, DualStackProfile og koordinator)"]
  Boot --> PubIp["mpath-pubip (dobbeltstack offentleg nettverksutforsking, BT IPv6 DHT og nettverksovervaking)"]
  Boot --> Ssh["mpath-ssh (nativ hio SSHv2 styringskanal)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (fler kjeldene DoH-parsing og forgiftningsfiltrering)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O flergatet statisk maskin)"]
  Hio --> Ctl["mpath-ctl (styreoppretting og samla signalering)"]
  Hio --> Punch
  Hio --> Link["mpath-link (lankadresse og AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Tettelegging og flerstrategistatisk enummering)"]

  Sim["mpath-sim (publish=false diskret nettverkssimulering og gjenbruksrele)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Koordinering av styringslaget og holingsprosess

`mpath-ctl` er berre avhengig av `mpath-codec` og `thiserror`, og er ikkje kopla til NAT-klassifisering, holingstrategi eller dataplanet. Slike signaleringsmeldingar blir isolerte i ein samla meldingskonne `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` som skil rom for rutetabell:

- `0x0000..=0x00FF`: Sessjonsinisialisering og forhandling av flergatet metametadatta
- `0x0100..=0x01FF`: Utsending av holingseigenskapar og tosidig kollisjonskoordinering
- `0x0200..=0x02FF`: Cone UDP flerport-samarbeidsholingsignalering
- `0300..=0x03FF`: Symmetrisk NAT portforutsiging og frekvensskannande holingssignalering
- `0x0400..=0x04FF`: Samtidig TCP-åpning koordineringssignalering
- `0x8000..=0xFFFF`: Eigne kontrollutvidingar for øvringre applikasjonar

```mermaid
sequenceDiagram
  participant A as Knut A (mpath-hio / simulering)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Knut B

  A->>Ctl: Oppretting av styringskanal (SSH stdio / rele / direkte tilkobling)
  Ctl-->>B: Opprette tosidig påliteleg styringskanal
  Note over A,B: Sikkerheitsvegen er klar, sessjon kan oppretast via RelayLink utan ventetid

  par Fase ein: Eigenskapsutveksling og rolluverdom (0x0100)
    A->>B: PunchProfile (NatType, kandidatadresse, local_nonce)
    B->>A: PunchProfile (NatType, kandidatadresse, remote_nonce)
  end
  Note over A,B: Når begge initierer holing samstundes, brukar ein local_nonce > remote_nonce statisk for å løyse kollisjonsjamstillstand

  alt direkte tilkoblingsvilkår oppfylt
    Note over A,B: Vel strategien ut frå 9x9 NAT-matrisa (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate samordna tida signalering
    B-->>A: PunchStrategy::respond svar og binding av lokal sokkel
    A<-->B: Samtidig utforsking på same handtak og PunchPacket-verifisering
    Note over A,B: Null fd-skifte, overlevering av Vec<PunchedPath> til mpath-core flergateagregering
  else symmetrisk vegg blokkerer eller vegetidsgrense
    Note over A,B: Overgang til tilbaketrekking og svartelisteberning, RelayLink blir halde som reservelag
  end
```

## Asynkron og kopifri design

- Fullføringsbasert eigedomsöverføring: `AsyncLink<B: OwnedBuf>` gjenopptek bufer eigedom via `send_to(dst, buf)` og `recv_from(buf)`, saman med `SlabPage` og `LocalSlabPool` for å oppnå null-hoggaing i stabile tilstand, automatisk aktiverer `UDP_SEGMENT` bulkforsending på Linux, og køyrer sømlaust på Windows og macOS.
- Avkopleing av kontrollplanet og dataplanet: `ControlBootstrap` og `ControlChannel` er berre ansvarleg for initial signal-etablering og uavhengig meldingsdistribusjon, og tilpassar seg SSH stdio, relay, eiga transport eller direkte oppstart.
- Symmetrisk utbytbar holing: `PunchStrategy<B, H>` kapslar samla aktiv ende `initiate` og passiv ende `respond`. Cone, Sym (inkludert EasyTier 84/25 sokkelarray og heil syklus LCG portskotting) og samtidige TCP-åpningstrategi er alle samanrekna i `mpath-punch`. `DualStackProfile` konkurrerer samstundes over fire uavhengige kanalar: offentleg IPv4, offentleg IPv6, dekte/indre IPv4 (Tailscale / LAN) og dekte IPv6. Første treff etablerer sessjonen, øvrig kanalar blir samla online via `HioMpPathAdder` varmt aggregering. Vegen MTU brukar IPv4 `1340->1472 B` og IPv6/dekte `1200->1452 B` familie-skilte utforsking, saman med `dont_frag_ok` vern, `EMSGSIZE` null RTT innsnauving av øvre grense og blanda strømsvart hol deteksjon for å nedsenkje og utforske på ny om nødvendig.
- Asynkron, blokkaudflengd flergate- og strømbasert tetteleggingsskedulering: Kvard blokkert veg blir tomt ut asynkront av eigne TX-oppgåver, som eliminerer langsomt vegen sin køhodblokkering. `StreamClass` tilordnar `Highspeed` (forseinkinggradient og tilfeldig pakketap er avkoppla, trTCM hastheitsgrens-adaptivt låses opp for ny utforsking) til høgstrøymings- og on-demand-strømar, og `Smooth` til bakgrunnssynkroniseringsstrømar, saman med ECF/BLEST heterogen RTT-skedulering for å unngå at offentleg nettverk og låg-forseinkingstuneller blandar seg og utløser omleggingsblokkering. TCP-underveg som er erklærde med `RELIABLE_STREAM` hoppa over pakkenivågjentak og sekundær tetteleggingskontroll.

## Val av nettverkssimulering og innebygd rammeverk

Samanlikning vanlege Rust-nettverkssimuleringsløysingar:

| Løysing                  | Verkningsmekanisme                                                                  | Bruksområde                                 | Tilpassing til `hio` og transportsstatisk maskin                                                                                                        |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Deterministisk virtuell klokke og kombinerbare køer                                 | UDP / QUIC protokkølstack                   | Tenkjemåten er mest lik, men ikkje native tilpassa `AsyncLink<OwnedBuf>` og flergate NAT-matrise                                                        |
| `turmoil`                | Intersepterer `tokio::net` og injiserer forseinking og pakketap                     | Tokio distribuerde tenester                 | Kopla til `tokio`, ikkje tilpassa sans-I/O og `hio`                                                                                                     |
| `madsim`                 | Byt ut Tokio-køyringsmiljøet og kapar klokke og tilfeldig kjelde                    | Tokio klynge deterministiske testar         | Sterkt kopla til `tokio`, fører til tungt køyringsmiljøkopling                                                                                          |
| `Linkem`                 | Linux `netns` og kjarneprosess `netem` virtuelt nettverkskort                       | Linux reelle binære svartboks slitetest     | Avhengig av Linux root-tillat, kan ikkje reproduserast i lokal ms-nivå på macOS                                                                         |
| [mpath-sim](./mpath-sim) | Deterministisk diskret hendingar-klokke, `LinkProfile` og 9-tilstandar virtuelt NAT | Protokkølkjarn, holingsmaskin og `hio`-driv | Null eksterne køyringsmiljøavhengigheiter, støttar ms-nivå reprodusering av bredbåndspakketap, ISP tokenbucket-hastheitsgrense og NAT-holing innan 10 s |

Simuleringspakken har `publish = false` i `Cargo.toml`. Problem blir fyrst reproduserte og retta offline i [mpath-sim](./mpath-sim), før fleirknut offentleg nettverkstest.

## Modulliste

Arbeidsområdet inneheld 17 tettet samdregne pakk med null `Arc` / `Mutex` / atomare variable og full `ihash`-statiske kontrollpunkt:

### Grunnleggjande grensesnitt og protokkøllager

- [mpath-codec](./mpath-codec): Binær kode- og avkodar, definerer `Reader`, `Writer`, `Encode` og `Decode`.
- [mpath-link](./mpath-link): Køyringsmiljøuavhengig lankadresse- og evnemodell, definerer kopifri asynkron `AsyncLink<B: OwnedBuf>`.
- [mpath-ctl](./mpath-ctl): Avkoppa styringstilkoblings- og signaleringskanalabstraksjon, definerer `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` og domenebasert `ControlMsg`.
- [mpath-doh](./mpath-doh): `hio`-basert fleirkjelde RFC 8484 DoH-parsarar, innebygd domestic og internasjonalt start IP-hviteliste, avskjermingskapling og forgiftningsfiltrering.
- [mpath-nat](./mpath-nat): 9-tilstand `NatType`-modell, RFC 5389 STUN kode- og avkoding, `NatClassifier` og NAT-PMP (RFC 6886) / PCP (RFC 6887) statisk kode- og avkoding.
- [mpath-pubip](./mpath-pubip): Dobbeltstack offentleg IPv4 / IPv6 utforsking, dekt nettverk (Tailscale/WireGuard) adresseskilte utvinning, BT IPv6 Mainline DHT (BEP 32 / BEP 42) og universitetspegel kalde start, plattformtvers avbrotshendingsovervaking og tverr-kjerne SPSC-buffert.
- [mpath-obfs](./mpath-obfs): Støttar ultrahast `ihash` blandingshovud (20 byte) og enkl-pass hardware `AES-128/256-GCM` / `AEGIS-128L` AEAD (32 byte), saman med `O(1)` sessjonsdemultiplexing og `2048` bits glidande vindu mot gjentaking.

### Tetteleggingskontroll, kjarn, holing og køyringsmiljølager

- [mpath-cc](./mpath-cc): Flerstrategistatisk enummering tetteleggingskontrollmotor (`Congestion` hevar delte `CoreState`, omfavner `Highspeed`, `Smooth`, `Balanced`, `Fixed` strategiar og varm bytting).
- [mpath-core](./mpath-core): Rent sans-I/O flergate ARQ statisk maskin, gir uavhengig pakkenumereringsrom, `FlightRing` fastlengd ringvorm inngåande sporing, glidande bitmapp `RecvBitmap`, tverrveg 64-bit `SNACK`, `ACK_FREQUENCY` frekvensreduksjon, `SkipSeq` pensjonering, `RELIABLE_STREAM` omgåing, mikrorundantale sluttpakkeklonering og `on_datagram_bytes` kopifri mottaksveg.
- [mpath-punch](./mpath-punch): Dobbeltstack samtidhollingkoordinering og flerstrategiimplementasjon, innebygd `DualStackProfile`, `PunchCoordinator` samt Cone UDP (`0x0200`), symmetrisk NAT forutsigingsfrekvensskanning (`0x0300`) og samtidige TCP-åpning (`0x0400`) strategiar.
- [mpath-hio](./mpath-hio): `hio`-basert enkjernar kopifri asynkront køyringsmiljø og transportsmiddel, gir `SlabPage`, `LocalSlabPool`, bulkforsending og -mottak med `UDP_SEGMENT` / `ECN_ECT0` offloading, 4-nivå bitmapp `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` dynamisk varmt vegtillegging og død vegs plassgjenvinning med `MpShardHandle`.
- [mpath-boot](./mpath-boot): Gjenbruksdyktig dual-stakk, 4-kanals punch-through, UDP-kappløying, TCP-samtidig opning, varm aggregasjon og roaming-oppstartslåg, for direkte tilkopling av overordna verktøy som `msync` og `bbb`.
- [mpath-ssh](./mpath-ssh): `hio`-basert nativ implementasjon av asynkron SSHv2 styringskanal, som kan forsende `ControlMsg` via standardstraum utan å avleie eksterne `ssh`-prosessar.

### Aplikasjonsterminal, synkroniseringsmotor og simuleringspakke

- [bbb-term](./bbb-term): Køyringsmiljøuavhengig terminalstatisk maskin (VT-parsarar, Screen-rasterdifferanseutrekning, ANSI inkremental rendering og lokal spekulasjonstilkjenningsemotor).
- [bbb](./bbb): Plattformtversflergate-svakt nettverk interaktiv terminal og enkellinja kommandoutføringar, som kombinerer `mpath-boot` full-kanal holing, `bbb-term` forutsigingsvising og sømlaus automatisk gjenkopling.
- [msync](./msync): Fleirvogs høgastads inkrementell synkroniseringsmotor basert på FastCDC-blokkering, rike-oppsummeringsjammføring, null-RTT inkrementell direkte overføring, `Rc<[ChunkMeta]>` og per-kjerne SPSC `ComputePool`, adaptiv `zstd`-pasjande, SSH-kontroll-oppstart, OS-tilfeldig fastsett mangeportsbasseng og avkopla UDP/TCP-konkurranse.
- [mpath-sim](./mpath-sim): Deterministisk diskret hendingar nettverkssimulering, ISP tokenbucket-hastheitsgrense, `ChannelData` gjenbruksrele `RelayLink`, 9-tilstandar virtuelt NAT og ende-til-ende feilinjeksjon og NAT-holings testepakk (`publish = false`).
