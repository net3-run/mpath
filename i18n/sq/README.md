# Arkitektura e transportimit me shumë rrugë dhe shumë bartës

`mpath` është shtresë e pavarur protokollish transportimi me shumë rrugë, e orientuar për nyje ndër platforma me vonesë të lartë, humbje të lartë paketime dhe fuqi llogaritjeje të dobët; përdor `hio` me driv i unifikuar asinkron në stil kompletues/gati dhe pu bufferesh me kopjim zero, duke zinxhiruar themelimin e lidhjes së sipërfaqes së kontrollit, thithjen e vrimave përmes NAT, dërgim-pranim me shumë bartës dhe kontrollin e mbylljes sipas rrjedhjeve në familje crate të huqshme.

## Kufijat e modulave dhe topologjia e varësisë

```mermaid
flowchart TD
  App["Aplikacioni i sipërm ose rrjeta virtuale"] --> Boot["mpath-boot (hapje vrimash me 4 kanale dy-stak, STUN, hapje e njëkohshme dhe ripërdorim i TCP-së)"]
  Msync["msync (motori i sinkronizimit inkremental me shumë rrugë dhe komanda)"] --> Boot
  Bbb["bbb (terminal ndër platforma me shumë rrugë për rrjetë të dobët, parashikim lokal dhe ripërlidhje transparente)"] --> Boot
  Bbb --> BbbTerm["bbb-term (analizë VT me mašinë shtatesh të pastër, sinkronizim diferenccial dhe parashikim lokal)"]
  Boot --> Hio["mpath-hio (runtime me kopjim zero i hio, bartësi UDP/TCP dhe shtresa e mbledhjes)"]
  Boot --> Obfs["mpath-obfs (konfuzim i rrjedhjeve bazuar në ihash dhe demultiplikim O(1) i seancave)"]
  Boot --> Punch["mpath-punch (strategji hapje vrimash dy-stak, DualStackProfile dhe koordinator)"]
  Boot --> PubIp["mpath-pubip (zbulim publlik dy-stak, BT IPv6 DHT dhe dëgjim rrjeti)"]
  Boot --> Ssh["mpath-ssh (kanal kontrolli SSHv2 natyror hio)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (analizë DoH me shumë burime dhe filtrim anti-vëllis)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (mašinë shtatesh me shumë rrugë sans-I/O)"]
  Hio --> Ctl["mpath-ctl (bootstrapping kontrolli dhe sinjalizim i unifikuar)"]
  Hio --> Punch
  Hio --> Link["mpath-link (adresa lidhjeje dhe AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion dhe enumera statike me shumë strategji)"]

  Sim["mpath-sim (simulim diskret i rrjetit me publish=false dhe ripërdorim relays)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Koordinimi i sipërfaqes së kontrollit dhe rrjedha e hapjes së vrimave

`mpath-ctl` varet vetëm nga `mpath-codec` dhe `thiserror`, nuk është i lidhur me klasifikimin NAT, strategjinë e hapjes së vrimave apo sipërfaqen e të dhënave. Të gjitha llojet e sinjalizimit izolohen në hapësirën e rrugëzimit përmes mbylljes së unifikuar të mesazheve `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }`:

- `0x0000..=0x00FF`: Inicjalizim i seancave dhe negociim i metadëta me shumë rrugë
- `0x0100..=0x01FF`: Shkëmbim i profileve të aftësisë së hapjes së vrimave dhe koordinim anti-takimi dy-sonans
- `0x0200..=0x02FF`: Sinjalizim i hapjes së vrimave Cone UDP me shumë porta
- `0x0300..=0x03FF`: Sinjalizim parashikimi portash NAT simetrik dhe skenimi i frekuencave
- `0x0400..=0x04FF`: Sinjalizim koordinimi të hapjes së njëkohshme TCP
- `0x8000..=0xFFFF`: Zgjerime kontrolli të customizuara për sipërfaqen e biznesit

```mermaid
sequenceDiagram
  participant A as Nyja A (mpath-hio / simulim)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Nyja B

  A->>Ctl: Themelimin e kanalit të kontrollit (SSH stdio / relays / lidhje direkte)
  Ctl-->>B: Themelimin e kanalit të kontrollit dydrejtues të besueshëm
  Note over A,B: Rruga mbështesëse e gatishme, seanca mund të themelohet me zero pritje përmes RelayLink

  par Faza e parë: Shkëmbim profili dhe gjyqimi i rolave (0x0100)
    A->>B: PunchProfile (NatType, adresa kandidat, local_nonce)
    B->>A: PunchProfile (NatType, adresa kandidat, remote_nonce)
  end
  Note over A,B: Kur të dyja palët nisnin hapjen e vrimave njëkohësisht, përballimi pritet me local_nonce > remote_nonce pa gjendje

  alt Kushtet e lidhjes direkte plotësohen
    Note over A,B: Zgjedhja e strategjisë sipas matricës 9x9 NAT (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: Sinjalizim koordinator me orar i PunchStrategy::initiate
    B-->>A: Përgjigje PunchStrategy::respond dhe lidhja e soketit lokal
    A<-->B: Provim konkurrent me të njëjtën anë dhe verifikim i PunchPacket
    Note over A,B: Kalim me zero fd i Vec<PunchedPath> te mpath-core për agregim me shumë rrugë
  else Mur simetrik i bllokuar ose rruga e prishur me çmimin
    Note over A,B: Hyrja në çmimin dhe mbrojtjen e listës së zezë, ruajtja e rrugës mbështesëse RelayLink
  end
```

## Dizajni asinkron dhe me kopjim zero

- Transfimi i titullimit kompletues: `AsyncLink<B: OwnedBuf>` kthen pronësinë e buferit përgjatë rrugës përmes `send_to(dst, buf)` dhe `recv_from(buf)`, bashkë me `SlabPage` dhe `LocalSlabPool` për zero alokime shirre në regjimin stabil, me aktivizim automatik të `UDP_SEGMENT` batch në Linux dhe ekzekutim të lëmuar në Windows dhe macOS.
- Zinxhirimi i sipërfaqes së kontrollit dhe sipërfaqes së të dhënave: `ControlBootstrap` dhe `ControlChannel` përgjigjen vetëm për sinjalizimin fillestar të themelit dhe shpërndarjen e mesazheve të palidhura, duke u përshtatur për SSH stdio, relays, transport custom ose guidim të drejtpërdrejtë.
- Hapje vrimash simetrike e huqshme: `PunchStrategy<B, H>` merr në mënyrë të unifikuar skenimin e aktiv `initiate` dhe pasiv `respond`; strategjitë Cone, Sym (përmbanë EasyTier 84/25 socket array dhe shpërthim portash LCG në të gjithë ciklin) dhe hapja e njëkohshme të TCP-së janë të integruara në `mpath-punch`; `DualStackProfile` konkurron njëkohësisht në katër kanale të pavarura: IPv4 publlik, IPv6 publlik, IPv4 mbulese/lokale (Tailscale / LAN) dhe IPv6 mbulesë; e para që godet themelon seancën, kanale të tjera agregohen në vijë me `HioMpPathAdder`; MTU i rrugës përdor zbulim me dallim midis IPv4 `1340->1472 B` dhe IPv6/mbulesë `1200->1452 B`, kombinuar me mbrojtje `dont_frag_ok`, kufi të ngushtë zero RTT `EMSGSIZE` dhe zbulim të zi i rrjedhjeve hibride për rënie sipas nevojës dhe ribotim.
- Shumë rrugë asinkrone pa bllokim dhe skedim mbylljeje sipas rrjedhjeve: Çdo rrugë bllokuese çdohehet asinkronisht nga një detyrë TX e pavarur, duke eliminuar bllokimin e kryes të radhës së rrugave të ngadalta; `StreamClass` i cakton `Highspeed` (ndarje nga gradienti i vonesës dhe humbja e rastësishme e paketime, shbllokim adaptiv i limitimit trTCM) për rrjedhje me nënkursim të lartë dhe on-demand, dhe `Smooth` për rrjedhje sinkronizimi në sfond, bashkë me ECF/BLEST skedim RTT heterogjen për të shmangur bllokimin e ripërcjelljes nga ekzekutimi i përzier i publlik dhe tunelit me vonesë të ulët; nën-rrugët TCP që deklarojnë `RELIABLE_STREAM` i kalojnë ripërsëritjen në nivel paketi dhe kontrollin e dytë të mbylljes.

## Zgjedhja e simulimit të rrjetit dhe kuadri i integruar

Krahasimi i zgjidhjeve të zakonshme të simulimit të rrjetit në Rust:

| Zgjidhja                 | Mekanizmi i funksionimit                                                       | Shtresa e përshtatshme                                              | Përputhja me `hio` dhe mašinën e shtatit të transportimit                                                                                                                    |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Ora virtuale e caktuar dhe radha e kombizuara                                  | Shtresa e protokolleve UDP / QUIC                                   | Ideja më e afërt, por nuk është e përshtatshme natyrisht për `AsyncLink<OwnedBuf>` dhe matricën NAT me shumë rrugë                                                           |
| `turmoil`                | Ndërpre kthimit `tokio::net` dhe injektim i vonesës dhe humbjes paketime       | Shërbime të shpërndara Tokio                                        | E lidhur me `tokio`, nuk është e përshtatshme për sans-I/O dhe `hio`                                                                                                         |
| `madsim`                 | Zëvendëson runtime-in e Tokio dhe mbledh orën dhe burimin e rastësishëm        | Teste të caktuara të grumbullit Tokio                               | E lidhur fort me `tokio`, sjell lidhje të rëndë runtime                                                                                                                      |
| `Linkem`                 | `netns` Linux dhe kartë rrjeti virtuale `netem` e bërthamës                    | Test i tensionit me binar real Linux në black-box                   | Varëse nga privilegjet root Linux, nuk mund të ripërcillet lokal në macOS në nivel milisekonde                                                                               |
| [mpath-sim](./mpath-sim) | Ora e caktuar e ngjarjeve diskrete, `LinkProfile` dhe NAT virtuale me 9 shtete | Bërthama e protokollit, mašina e hapjes së vrimave dhe driv i `hio` | Zero varësi runtime jasht, mbështet ripërcellim në nivel milisekonde brenda 10s i humbjes së paketimeve në WAN, limitimit të bukut të tokeneve ISP dhe hapjes së vrimave NAT |

Paketi i simulimit vendos `publish = false` në `Cargo.toml`; problemat zgjidhen me parë përmes ripërcellimit dhe korrigjimit offline në [mpath-sim](./mpath-sim), pastaj bëhet testimi i drejtpërdrejtë në rrjetë publike me shumë mjete.

## Lista e modulave

Hapësira e punës përmban 17 paka të ngjeshme, me zero `Arc` / `Mutex` / variabla atomike dhe portë statike të plotë `ihash`:

### Shtresa e interfaqave bazë dhe e protokolleve

- [mpath-codec](./mpath-codec): Kodues-shkodues binar, përcakton `Reader`, `Writer`, `Encode` dhe `Decode`.
- [mpath-link](./mpath-link): Model i adresave të lidhjes dhe i bitave të aftësisë pa lidhje runtime, përcakton `AsyncLink<B: OwnedBuf>` asinkrone me kopjim zero.
- [mpath-ctl](./mpath-ctl): Abstraksion i zinxhiruar i themelit dhe kanaleve sinjalizuese të sipërfaqes së kontrollit, përcakton `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` dhe `ControlMsg` të ndarë sipas fushave.
- [mpath-doh](./mpath-doh): Analizues DoH me shumë burime RFC 8484 bazuar në `hio`, me listë të bardhë të integruar IP guidimi brenda dhe jashtë vendit, gara hedhjeje dhe filtrim anti-vëllis.
- [mpath-nat](./mpath-nat): Model `NatType` me 9 shtete, kodues-shkodues RFC 5389 STUN, `NatClassifier` dhe kodues-shkodues pa gjendje NAT-PMP (RFC 6886) / PCP (RFC 6887).
- [mpath-pubip](./mpath-pubip): Zbulim publlik dy-stak IPv4 / IPv6, ekstraktim i adresave të rrjetit mbulesë (Tailscale/WireGuard) sipas anëve, BT IPv6 Mainline DHT (BEP 32 / BEP 42) dhe ngritje e ftohtë nga pasqyrat e universiteteve, dëgjim i ngjarjeve prishjeje ndër platforma dhe cache SPSC ndër thela.
- [mpath-obfs](./mpath-obfs): Mbështet kokë konfuzimi `ihash` me shpejtësi të lartë (20 bajte) dhe AEAD me një kalim hardware `AES-128/256-GCM` / `AEGIS-128L` (32 bajte), e kombinuar me demultiplikim `O(1)` të seancave dhe dritare lëvizëse `2048` bitesh anti-rilansim.

### Shtresa e kontrollit të mbylljes, bërthamës, hapjes së vrimave dhe runtime

- [mpath-cc](./mpath-cc): Motor kontrolli mbylljeje me enumera statike me shumë strategji (`Congestion` ngrit `CoreState` të përbashkët, përfshin strategjitë `Highspeed`, `Smooth`, `Balanced`, `Fixed` dhe ndërrim në nxehtë).
- [mpath-core](./mpath-core): Mašinë shtatesh ARQ me shumë rrugë e pastër sans-I/O, ofron hapësirë të pavarur numerimi paketime, ndjekje nën-dërgimi me rreze fiks `FlightRing`, bit-map lëvizës `RecvBitmap`, `SNACK` 64-bit ndër rrugë, ulje frekence `ACK_FREQUENCY`, pensionim `SkipSeq`, rrugë kallorese `RELIABLE_STREAM`, klonim i teftës paketimeve me redundancë të vogël dhe rrugë prirjeje me kopjim zero `on_datagram_bytes`.
- [mpath-punch](./mpath-punch): Koordinim i hapjes së vrimave dy-stak konkurrente dhe implementim me shumë strategji, me `DualStackProfile`, `PunchCoordinator` dhe strategjitë Cone UDP (`0x0200`), skenim parashikues NAT simetrik (`0x0300`) dhe hapje e njëkohshme TCP (`0x0400`).
- [mpath-hio](./mpath-hio): Runtime asinkron me kopjim zero në thell të vetëm dhe bartës transporti bazuar në `hio`, ofron `SlabPage`, `LocalSlabPool`, dërgim-pranim batch dhe shkarkesë `UDP_SEGMENT` / `ECN_ECT0`, `MuxTimerWheel` bit-map me 4 nivele, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` shtim dinamik në nxehtë i rrugëve dhe rimëkthim i slotave të rrugave vdekur me `MpShardHandle`.
- [mpath-boot](./mpath-boot): Shtresë e ripërdorshme guidimi me hapje vrimash dy-stak 4 kanale, gara UDP, hapje e njëkohshme TCP, agregim në nxehtë dhe roam, e cila ndihet për mjete të sipërme si `msync` dhe `bbb` për lidhje të drejtpërdrejtë.
- [mpath-ssh](./mpath-ssh): Kanal asinkron i sipërfaqes së kontrollit SSHv2 i implementuar natyrshëm me `hio`, i cili transporton `ControlMsg` përmes rrjedhave standarde pa nevojë për të lindur proces të jashtëm `ssh`.

### Terminali i aplikacionit, motori i sinkronizimit dhe paketi i simulimit

- [bbb-term](./bbb-term): Mašinë shtatesh terminali pa varësi runtime (analizues VT, llogaritje diferencciale të rrjetës Screen, vizatim inkremental ANSI dhe motor parashikimi lokal i ripërcjelljes).
- [bbb](./bbb): Terminal ndërveprimi ndër platforma me shumë rrugë për rrjetë të dobët dhe mjete ekzekutimi komandash në një rresht, e kombinuar me hapje vrimash të gjitha kanaleve `mpath-boot`, ripërcjellje parashikuese `bbb-term` dhe ripërlidhje automatike të lëmuar.
- [msync](./msync): Motor i sinkronizimit inkremental me shumë rrugë me shpejtësi të lartë, bazuar në ndarje FastCDC, krahasim i përkujtimeve të anëve, shtyrje inkrementale zero RTT, `Rc<[ChunkMeta]>` dhe `ComputePool` SPSC për thell, kalim adaptiv `zstd`, guidim kontrolli SSH, pu portash shumëfish të fiksuar rastësisht nga OS dhe konkurrencë e zinxhiruar UDP/TCP.
- [mpath-sim](./mpath-sim): Paketi i testimit me simulim diskret të caktuar të ngjarjeve rrjeti, limitim me bukun e tokeneve ISP, ripërdorim `ChannelData` relays `RelayLink`, NAT virtuale me 9 shtete dhe injektim dëmtimesh nga skeda deri te skeda dhe teste hapje vrimash NAT (`publish = false`).
