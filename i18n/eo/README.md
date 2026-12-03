# Multipatra Multvetura Transdona Arkitekturo

`mpath` estas sendependa multipatra transdona protokola stako celita al altlatencaj, altperdaj kaj malfortkapacitaj transplatformaj nodoj, kiu uzas `hio`-an unuigitan asinhronan ŝovilon (kompletigan/pretaĵan) kaj nulkopiejan bufran poĉon, kaj decoplas kontrolplanan konektadon, NAT-tranperforan forpikadon, multveturan sendon kaj ricevon, kaj po-flu-an trengopresan kontrolon en enplukatan crate-familion.

## Modula Limoj kaj Dependa Topologio

```mermaid
flowchart TD
  App["Supraj aplikaĵoj aŭ virtuala reto"] --> Boot["mpath-boot (du-staka 4-kanala forpikado, STUN, TCP samtema malfermo kaj reuzgvidado)"]
  Msync["msync (multipatra inkrementa sinkroniga inĝeno kaj komandlinio)"] --> Boot
  Bbb["bbb (transplatforma multipatra malforta-reta terminalo, loĝa antaŭdirado kaj senpercepta rekonekto)"] --> Boot
  Bbb --> BbbTerm["bbb-term (pura ŝtata-maŝina VT-analizo, diferenca sinkronigo kaj loĝa antaŭdirado)"]
  Boot --> Hio["mpath-hio (hio nulkopia funkcistempo, UDP/TCP veturoj kaj ensencaĵa tavolo)"]
  Boot --> Obfs["mpath-obfs (baze ihash flua konfuzo kaj O(1) sesia demultiplexado)"]
  Boot --> Punch["mpath-punch (du-staka forpikada strategio, DualStackProfile kaj koordinatoro)"]
  Boot --> PubIp["mpath-pubip (du-staka publika-reta detektado, BT IPv6 DHT kaj reta aŭskultado)"]
  Boot --> Ssh["mpath-ssh (nature hio SSHv2 kontrolkanalo)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (multfonta DoH analizo kaj antiverena filtrado)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O multipatra ŝtata maŝino)"]
  Hio --> Ctl["mpath-ctl (kontrola gvidado kaj unuigita signalado)"]
  Hio --> Punch
  Hio --> Link["mpath-link (ligara adreso kaj AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion kaj multstrategia statika enumeracio)"]

  Sim["mpath-sim (publish=false diskreta reta simulado kaj reuzjmezo)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Kontrola Tavola Koordino kaj Forpikada Proceso

`mpath-ctl` dependas nur de `mpath-codec` kaj `thiserror`, ne kupleksas NAT-klasifikadon, forpikadan strategion aŭ datplanon. Diversaj signaloj uzas unuigitan mesaĝan envelopon `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` por izoli la routeradan spacon:

- `0x0000..=0x00FF`: sesia komigo kaj multipatra metainforma intertraktado
- `0x0100..=0x01FF`: forpikada kapableca profila interŝanĝo kaj duflanka antiverena koordino
- `0x0200..=0x02FF`: Cone UDP multporta kooperativa forpikada signalado
- `0x0300..=0x03FF`: simetria NAT porta antaŭdirado kaj skana forpikada signalado
- `0x0400..=0x04FF`: TCP samtema malferma koordina signalado
- `0x8000..=0xFFFF`: supraj aplikaj taskoj memdifita kontrola etendo

```mermaid
sequenceDiagram
  participant A as Nodo A (mpath-hio / Simulado)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Nodo B

  A->>Ctl: Establi kontrolkanalon (SSH stdio / jmezo / rekta)
  Ctl-->>B: Establi duvian fidindan kontrolkanalon
  Note over A,B: Bazvoja vojo preta, eblas sesii per RelayLink sen atendado

  par Fazo 1: Profila interŝanĝo kaj rula juĝo (0x0100)
    A->>B: PunchProfile (NatType, kandidatadreso, local_nonce)
    B->>A: PunchProfile (NatType, kandidatadreso, remote_nonce)
  end
  Note over A,B: Ambaŭ samteme forpikante, senŝtate rompi antiveran malsekvon laŭ local_nonce > remote_nonce

  alt Rekta kondicio plenumita
    Note over A,B: Strategion elektas laŭ 9x9 NAT-matrico (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate kooperativa tempiga signalado
    B-->>A: PunchStrategy::respond respondas kaj ligas lokan sokelon
    A<-->B: Sammanĝa konkura detektado kaj PunchPacket-valido
    Note over A,B: Nul-fd transigo de Vec<PunchedPath> al mpath-core multipatra agregado
  else Simetria muro blokas aŭ voja tempeto reiras
    Note over A,B: Eniras reiroprotektadon kaj nigralistan protekton, RelayLink kiel rezervo
  end
```

## Asinhra kaj Nulkopia Dezajno

- Kompletiga poseda transigo: `AsyncLink<B: OwnedBuf>` per `send_to(dst, buf)` kaj `recv_from(buf)` renovas bufran posedon laŭ la sama vojo, kun `SlabPage` kaj `LocalSlabPool` atingante stabilan nul-heapan allokadon, aŭtomate aktivante `UDP_SEGMENT`-an grosan sendon en Linux, kaj senhele funkciantan en Windows kaj macOS.
- Kontrolplana kaj datplana decoplo: `ControlBootstrap` kaj `ControlChannel` respondu nur por komenca signala konektado kaj nekupleksa mesaĝa disdonado, adaptante SSH stdio, jmezadon, memdifitan transdonon aŭ rektan gvidadon.
- Simetria enplukata forpikado: `PunchStrategy<B, H>` unuige enkapsulas aktivan `initiate` kaj pasivan `respond`; Cone, Sym (kun EasyTier 84/25 sokela arayejo kaj tuta cikla LCG porta pado) kaj TCP samtema malfermo estas ĉiuj integritaj en `mpath-punch`; `DualStackProfile` samteme konkure testas kvar sendependajn kanalojn: publika IPv4, publika IPv6, kovraro/lana IPv4 (Tailscale / LAN) kaj kovrara IPv6 — la unua trefo tuji establas sesion, la ceteraj kanaloj varm-agregiĝas rekte per `HioMpPathAdder`; voja MTU uzas IPv4 `1340->1472 B` kaj IPv6/kovraro `1200->1452 B` klana distingan detektadon, kun `dont_frag_ok` protektado, `EMSGSIZE` nul-RTT mallarĝiga supralimo kaj miksa-flua nigra-trua detektado por laŭpeto malsupriga redetektado.
- Asinhra senbloka multipatra kaj po-flua trengopresa ŝatego: ĉiu blokeca vojo elmalpleniĝas asinkrone de nependa TX-tasko, forigante malrapidvoja fronta bloko; `StreamClass` aldonas `Highspeed` al alt-flua kaj po-peta fluej (latenca deklivo kaj hazarda perdado decoplitaj, trTCM limeta adaptiva malsperma redetektado), kaj `Smooth` al fona sinkrona fluejo, kun ECF/BLEST heterogena RTT-ŝatego por eviti publik-rete kaj malaltlatenca tunel-voja miksan funkcion ekigi reordigan blokon; TCP sub-vojoj deklaratante `RELIABLE_STREAM` saltas paka resendadon kaj duan trengopresan kontrolon.

## Retan Simulaĵan Elekton kaj Enkonstruitan Kadron

Komparo de kutimaj Rust retaj simulaĵaj soloj:

| Solvo                    | Funkcia mekanismo                                                         | Taŭga nivelo                                | Konkordo kun `hio` kaj transdona ŝtata maŝino                                                                                                   |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Determina virtuala horloĝo kaj kombineblaj vicoj                          | UDP / QUIC protokola stako                  | Plej proksima koncipo, sed ne nature adaptas `AsyncLink<OwnedBuf>` kaj multipatan NAT-matricon                                                  |
| `turmoil`                | Interceptas `tokio::net` por enmeti latencon kaj perdadon                 | Tokio distribuitaj servoj                   | Ligita al `tokio`, ne taŭga por sans-I/O kaj `hio`                                                                                              |
| `madsim`                 | Anstataŭas Tokio-runtajmon kaj peras horloĝon kaj hazardan fonton         | Tokio klustra determinado                   | Fortan ligo al `tokio`, enportante pezan runda-tempan kupleksadon                                                                               |
| `Linkem`                 | Linux `netns` kaj kerna `netem` virtuala retkarto                         | Linux reela binara nigrakutaj premtestoj    | Dependas de Linux-root-permesoj, ne eblas lokale再现 en macOS je milisegunda skalo                                                              |
| [mpath-sim](./mpath-sim) | Determina diskreta evento-horloĝo, `LinkProfile` kaj 9-stata virtuala NAT | Protokola kerno, forpikilo kaj `hio`-ŝovilo | Nulaj eksteraj runda-tempaj dependoj, subtenas milisegrandan reproducton de VVAn perdon, ISP token-bucket limiton kaj NAT-forpikadon ene de 10s |

La simulada pako estas konfigita per `publish = false` en `Cargo.toml`; problemoj unue reprodukiĝas kaj resanatiĝas ofline en [mpath-sim](./mpath-sim), poste faras multnudan publikan retestadon.

## Modula Listo

La laborspaco enhavas 17 altkoherecajn pakaĵojn, ĉiujn kun nulaj `Arc` / `Mutex` / atomaŝoj kaj plena `ihash`-statigita pordo:

### Bazaj Interfacoj kaj Protokola Tavolo

- [mpath-codec](./mpath-codec): binara en- kaj el-kodilo, difinanta `Reader`, `Writer`, `Encode` kaj `Decode`.
- [mpath-link](./mpath-link): runda-tempo-nekupleksa ligara adresa kaj kapableca bita modelo, difinanta nulkopian asinhron `AsyncLink<B: OwnedBuf>`.
- [mpath-ctl](./mpath-ctl): decopla kontrolplana konektado kaj signala kanala abstraho, difinanta `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` kaj domena `ControlMsg`.
- [mpath-doh](./mpath-doh): `hio`-baza multfonta RFC 8484 DoH-analizilo, kun enkonstruitaj hejma kaj foreigna gvida IP-blanklisto, kontraŭkura kurkompeto kaj antiverena filtrado.
- [mpath-nat](./mpath-nat): 9-stata `NatType`-modelo, RFC 5389 STUN en- kaj el-kodado, `NatClassifier` kaj NAT-PMP (RFC 6886) / PCP (RFC 6887) senŝtata en- kaj el-kodado.
- [mpath-pubip](./mpath-pubip): du-staka publika IPv4 / IPv6 detektado, kovraro (Tailscale/WireGuard) adresa spura elsendo, BT IPv6 Mainline DHT (BEP 32 / BEP 42) kaj universitata spegula malvarma komenco, transplatforma malkonekta eventa aŭskultado kaj transnuka SPSC-kaŝmemo.
- [mpath-obfs](./mpath-obfs): subtenas ultra-rapidan `ihash`-konfuzan kapon (20 bajtoj) kaj unu-pasan harvaran `AES-128/256-GCM` / `AEGIS-128L` AEAD (32 bajtoj), kun `O(1)` sesia demultiplexado kaj `2048`-bita glitanta fenestra antireplayo.

### Trengopresa Kontrolo, Kerno, Forpikado kaj Runda-Tempa Tavolo

- [mpath-cc](./mpath-cc): multstrategia statika enumeracia trengopresa kontrola inĝeno (`Congestion` altas komunan `CoreState`, kovrante `Highspeed`, `Smooth`, `Balanced`, `Fixed` strategiojn kaj varmŝanĝon).
- [mpath-core](./mpath-core): pura sans-I/O multipatra ARQ-ŝtata maŝino, provanta sendependan paknumeran spacon, `FlightRing`-fiks-longan cirklan en-vojan spuradon, glitantan bitmapon `RecvBitmap`, inter-vojan 64-bitan `SNACK`, `ACK_FREQUENCY` frekvencmalkrementon, `SkipSeq` forigon, `RELIABLE_STREAM` laŭvojon, mikan redundan voston pakon kopion kaj `on_datagram_bytes` nulkopian ricevvojon.
- [mpath-punch](./mpath-punch): du-staka konkura forpikada koordino kaj multstrategia realigo, kun enkonstruitaj `DualStackProfile`, `PunchCoordinator` kaj Cone UDP (`0x0200`), simetria NAT antaŭdira skana (`0x0300`), TCP samtema malfermo (`0x0400`) strategioj.
- [mpath-hio](./mpath-hio): `hio`-baza ununuka nulkopia asinhra runda tempo kaj transdona veturo, provanta `SlabPage`, `LocalSlabPool`, grosan sendoricevon kaj `UDP_SEGMENT` / `ECN_ECT0` malŝarĝon, 4-nivelan bitmapan `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` dinamikan varm-aldontan vojon, mortintvoja slotan rekuperadon kaj `MpShardHandle`.
- [mpath-boot](./mpath-boot): reuzebla du-staka 4-kanala forpikado, UDP kurkompeto, TCP samtema malfermo, varm-agregado kaj rando gvida tavolo, por rekta konektado de `msync` kaj `bbb` kaj aliaj supraj iloj.
- [mpath-ssh](./mpath-ssh): `hio`-nature realigita asinhra SSHv2 kontrolplana kanalo, transante `ControlMsg` per normalaj fluoj sen neceso forkigi eksteran `ssh`-procezon.

### Aplikaj Terminaloj, Sinkroniga Inĝeno kaj Simulada Pako

- [bbb-term](./bbb-term): sen runda-tempaj dependecoj terminala ŝtata maŝino (VT-analizilo, Screen-rastera diferenc-kalkulo, ANSI inkrementa rendado kaj loka spekula ekho-inĝeno).
- [bbb](./bbb): transplatforma multipatra malforta-reta interaga terminalo kaj unulinia ordena ekzeka ilo, kun `mpath-boot` tuta-kanala forpikado, `bbb-term` antaŭdira ekho kaj senhele aŭtomata rekonekto.
- [msync](./msync): FastCDC-bloka, intervala rezuma komparo, nul-RTT inkrementa rekta sendado, `Rc<[ChunkMeta]>` kaj po-nuka SPSC `ComputePool`, adapta `zstd` trala pasigo, SSH kontrola gvidado, operacisistemeca hazarde fiksa multporta poĉo kaj decoplita UDP/TCP konkureca multipatra alt-inkrementa sinkroniga inĝeno.
- [mpath-sim](./mpath-sim): determino diskreta evento-reta simulado, ISP token-bucket limitado, `ChannelData` reuzjmeza `RelayLink`, 9-stata virtuala NAT kaj fin-ĝis-fina difekta enmetado kaj NAT-forpikada testopako (`publish = false`).
