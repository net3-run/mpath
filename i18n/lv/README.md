# Vairāku ceļu un nesēju pārsūtīšanas arhitektūra

`mpath` ir neatkarīgs vairāku ceļu pārsūtīšanas protokolu stabs, paredzēts augstas aizkavēšanas, augsta paketu zuduma un zemas aprēķinu jaudas starpplatformu mezgliem; izmanto `hio` pabeigšanas/gatavības vienoto asinhrono vadību un nulles kopēšanas buferu pulku, atdalot kontroles plāna savienošanu, NAT caursitšanu, daudzu nesēju saņemšanu un sūtīšanu un straumes bāzes sastrāguma kontroli modulārajā crate ģimenē.

## Moduļu robežas un atkarību topoloģija

```mermaid
flowchart TD
  App["Augšslāņa lietojumi vai virtuālie tīkli"] --> Boot["mpath-boot (divstabu 4 kanālu caursitšana, STUN, TCP vienlaicīgā atvēršana un atkārtota izmantošanas uzsākšana)"]
  Msync["msync (vairāku ceļu inkrementālā sinhronizācijas motors un komandrindiņa)"] --> Boot
  Bbb["bbb (starpplatformu vairāku ceļu vājo tīkla terminālis, lokālā prognoze un caurredzama pārsavienošanās)"] --> Boot
  Bbb --> BbbTerm["bbb-term (tīras stāvokļa mašīnas VT izpēde, atšķirību sinhronizācija un lokālā prognoze)"]
  Boot --> Hio["mpath-hio (hio nulles kopēšanas izpildes vide, UDP/TCP nesēji un savācotājs)"]
  Boot --> Obfs["mpath-obfs (ihash pamata straumes šifrēšana un O(1) sesiju demultiplexing)"]
  Boot --> Punch["mpath-punch (divstabu caursitšanas stratēģijas, DualStackProfile un koordinators)"]
  Boot --> PubIp["mpath-pubip (divstabu publiskā tīkla noteikšana, BT IPv6 DHT un tīkla apskate)"]
  Boot --> Ssh["mpath-ssh (īpaša hio SSHv2 kontroles kanāla)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (daudzavotu DoH rezolu un pret-sabiedēšanas filtrs)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O vairāku ceļu stāvokļa mašīna)"]
  Hio --> Ctl["mpath-ctl (kontroles uzsākšana un vienota signalizācija)"]
  Hio --> Punch
  Hio --> Link["mpath-link (kanāla adreses un AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion un daudzu stratēģiju statiskais skaitījums)"]

  Sim["mpath-sim (publish=false diskrēta tīkla simulācija un atkārtota izmantošanas starpstationā)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Kontroles slāņa koordinācija un caursitšanas plūsma

`mpath-ctl` ir atkarīgs tikai no `mpath-codec` un `thiserror`, nesadarbojas ar NAT klasifikāciju, caursitšanas stratēģijām vai datu plāni. Visi signāli tiek izolēti caur vienojošu ziņu aplopi `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` marušanas telpu:

- `0x0000..=0x00FF`: sesijas inicializācija un vairāku ceļu metadatu pārrunas
- `0x0100..=0x01FF`: caursitšanas spēju profila apmaiņa un abu galu sadursmju novēršanas koordinācija
- `0x0200..=0x02FF`: Cone UDP vairāku portu sadarbošanās caursitšanas signāli
- `0x0300..=0x03FF`: simetriskā NAT porta prognoze un frekvenču slaucīšanas caursitšanas signāli
- `0x0400..=0x04FF`: TCP vienlaicīgās atvēršanas koordinācijas signāli
- `0x8000..=0xFFFF`: augšslāņa pakalpojumu pielāgota kontroles paplašinājumi

```mermaid
sequenceDiagram
  participant A as Mezglis A (mpath-hio / simulācija)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Mezglis B

  A->>Ctl: kontroles kanāla izveidošana (SSH stdio / starpstationā / tiešs savienojums)
  Ctl-->>B: divvirziena uzticamā kontroles kanāla izveide
  Note over A,B: rezervētais ceļš ir gatavs, sesiju var izveidot caur RelayLink ar nullas gaidīšanu

  par 1. fāze: profila apmaiņa un lomu noteikšana (0x0100)
    A->>B: PunchProfile (NatType, kandidātu adreses, local_nonce)
    B->>A: PunchProfile (NatType, kandidātu adreses, remote_nonce)
  end
  Note over A,B: ja abi vienlaikus sāk caursitšanu, tad local_nonce > remote_nonce bezstāvoklīgi novērš sadursmju izstiešanos

  alt tiešās savienošanas nosacījumi izpildīti
    Note over A,B: stratēģija tiek izvēlēta pēc 9x9 NAT matricas (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate saskaņotas hronometras signāli
    B-->>A: PunchStrategy::respond atbilde un lokālā ligzdas piesaiste
    A<-->B: viena un tā paša roktava konkurentais izpēdes un PunchPacket validācija
    Note over A,B: nulles fd pārslēgšanās, pārsūtot Vec<PunchedPath> uz mpath-core vairāku ceļu agregāciju
  else simetriskās sienas bloķējums vai ceļa saskaņas saskaņas
    Note over A,B: pāreja uz saskaņu un melnā saraksta aizsardzību, saglabājot RelayLink rezervēto ceļu
  end
```

## Asinhronā un nulles kopēšanas arhitektūra

- Pabeigšanas īpašnieka nodošana: `AsyncLink<B: OwnedBuf>` ar `send_to(dst, buf)` un `recv_from(buf)` atgriež bufera īpašnieku pa to pašu ceļu, kopā ar `SlabPage` un `LocalSlabPool` nodrošinot stabilu nulles krātuves sadali; Linux automātiski ieslēdz `UDP_SEGMENT` grupējumu, Windows un macOS darbojas bez šķēršļiem.
- Kontroles un datu plānu atdalīšana: `ControlBootstrap` un `ControlChannel` ir atbildīgi tikai par sākotnējo signālu savienošanu nekopīgu ziņu izplatīšanu, pielāgojot SSH stdio, starpstationām, pielāgotām pārsūtīšanām vai tiešu uzsākšanu.
- Simetriski modulāra caursitšana: `PunchStrategy<B, H>` apvienoti aploko aktīvo galu `initiate` un pasīvo galu `respond`; Cone, Sym (ieskaitot EasyTier 84/25 ligzdu masīvu un pilna cikla LCG porta šķidrumu) un TCP vienlaicīgās atvēršanas stratēģijas ir integrētas `mpath-punch` apakšā; `DualStackProfile` vienlaikus konkurenti publisko IPv4, publisko IPv6, pārklājuma/tīkla IPv4 (Tailscale / LAN) un pārklājuma IPv6 četrus neatkarīgus kanālus — pirmais izstrādātie izveido sesiju, pārējie kanāli tiek tiešsaistē karsti agregēti caur `HioMpPathAdder`; ceļa MTU izmanto IPv4 `1340->1472 B` un IPv6/pārklājuma `1200->1452 B` atšķirīgu izpēdi, kopā ar `dont_frag_ok` aizsardzību, `EMSGSIZE` nulles RTT sašaurinātas augšējās robežas un sajauktu straumu melnās bedres detekciju, lai nepieciešamības gadījumā samazinātu un atkārtotu izpēdi.
- Asinhrona, neblokējoša vairāku ceļu un straumes bāzes sastrāguma vadīšana: katrs bloķējošais ceļš tiek asinhroni iztukšots ar neatkarīgu TX uzdevumu, iznīcinot lēna ceļa galā izstiešanos; `StreamClass` augstas caurlaidības un VOD straumēm piešķir `Highspeed` (aizkavējas gradientu un nejaušu paketu zudumu atdalīšana, trTCM ierobežošanas adaptīvā atvēršana atkārtotai izpēdei), fonā sinhronizācijas straumēm piešķir `Smooth`, un kombinē ar ECF/BLEST heterogēnu RTT vadīšanu, lai novērstu publiskā tīkla un zemās aizkavējas tuneļu sajaukšanu, kas izsauc pārkārtošanas bloķēšanu; TCP apakšceļi, kas deklarē `RELIABLE_STREAM`, izlaiž pakotu līmeņa pārsūtīšanu un otrreizējo sastrāguma kontroli.

## Tīkla simulācijas izvēle un iebūvētais rāmeklis

Rust izplatīto tīkla simulācijas risinājumu salīdzinājums ir šāds:

| Risinājums               | Darbības mehānisms                                                                      | Pieteicamais līmenis                                    | Saderība ar `hio` un pārsūtīšanas stāvokļa mašīnu                                                                                                                  |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Deterministsks virtuālais pulkstenis un kombinējami rindas                              | UDP / QUIC protokola stabs                              | Visu tuvākā pieeja, bet nav tieši pielāgots `AsyncLink<OwnedBuf>` un vairāku ceļu NAT matricai                                                                     |
| `turmoil`                | Ielaužas `tokio::net`, injicē aizkavēšanu un paketu zudumu                              | Tokio sadalītie pakalpojumi                             | Saitots ar `tokio`, neder sans-I/O un `hio`                                                                                                                        |
| `madsim`                 | Aizvieto Tokio izpildes vidi un pārņem pulksteni un nejaušības avotu                    | Tokio klastera determinisms testē                       | Spēcīgi saistīts ar `tokio`, ievieš smagu izpildes vides saikni                                                                                                    |
| `Linkem`                 | Linux `netns` un kodola `netem` virtuālā tīkla karte                                    | Linux reāla binārā melnās kastes slodzes tests          | Atkarīgs no Linux root tiesībām, nevar vietēji reproducēt milisekundes līmenī macOS                                                                                |
| [mpath-sim](./mpath-sim) | Deterministsks diskrēta notikumu pulkstenis, `LinkProfile` un 9 stāvokļu virtuālais NAT | Protokola kodols, caursitšanas ierīce un `hio` vadītājs | Nulles ārējo izpildes vides atkarības, atbalsta 10 s milisekundes līmeņa reproducēšanu plašā tīkla paketu zudumu, ISP token bucket ierobežojumu un NAT caursitšanu |

Simulācijas paka `Cargo.toml` iestatītā `publish = false`; problēmas vispirms tiek offline reproducētas un labotas [mpath-sim](./mpath-sim), pēc tam veikti daudzu mašīnu publiskā tīkla reālie testi.

## Moduļu saraksts

Darba telpā ir 17 augsti kohezīvās pakas, pilnībā aktivizēta nulle `Arc` / `Mutex` / atomārie mainīgie un pilnīga `ihash` statiskā vārtu kontrole:

### Pamata saskarņu un protokolu slānis

- [mpath-codec](./mpath-codec): binārais kodētājs/atkodētājs, definē `Reader`, `Writer`, `Encode` un `Decode`.
- [mpath-link](./mpath-link): kanāla adreses un spēju bitu modelis bez izpildes vides saiknes, definē nulles kopēšanas asinhrono `AsyncLink<B: OwnedBuf>`.
- [mpath-ctl](./mpath-ctl): atdalīta kontroles plāna savienošanas un signālu kanāla abstrakcija, definē `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` un daļas `ControlMsg`.
- [mpath-doh](./mpath-doh): `hio` bāzes daudzavotu RFC 8484 DoH rezolvents, ar iebūvētu Ķīnas un ārzemju bootstrap IP baltā saraksta, hedžošanas sacīkstes un sabiedēšanas filtru.
- [mpath-nat](./mpath-nat): 9 stāvokļu `NatType` modelis, RFC 5389 STUN kodēšana/atkodēšana, `NatClassifier` un NAT-PMP (RFC 6886) / PCP (RFC 6887) stāvokļu neesamā kodēšana/atkodēšana.
- [mpath-pubip](./mpath-pubip): divstabu publiskā tīkla IPv4 / IPv6 noteikšana, pārklājuma tīkla (Tailscale/WireGuard) adrešu stāvokļu atdalīšana, BT IPv6 Mainline DHT (BEP 32 / BEP 42) un augstskolu spoguļu aukstā starta, starpplatformu savienojuma zuduma notikumu apskate un starpprocusu SPSC kešatmiņa.
- [mpath-obfs](./mpath-obfs): atbalsta ātrā `ihash` šifrēšanas galviņu (20 baiti) un vienkāršas aparatūras `AES-128/256-GCM` / `AEGIS-128L` AEAD (32 baiti), kopā ar `O(1)` sesiju demultiplexing un `2048` bitu slīdošo loga atkārtotas atkārtošanās novēršanu.

### Sastrāguma kontrole, kodols, caursitšana un izpildes vides slānis

- [mpath-cc](./mpath-cc): daudzu stratēģiju statiskais sastrāguma kontroles motors (`Congestion` uzlabo kopīgo `CoreState`, ietver `Highspeed`, `Smooth`, `Balanced`, `Fixed` stratēģijas un karšu pārslēgšanu).
- [mpath-core](./mpath-core): tīra sans-I/O vairāku ceļu ARQ stāvokļa mašīna, nodrošina neatkarīgu pakotu numuru telpu, `FlightRing` noteikta garuma cirta in-flight sekošana, slīdošā bitu karte `RecvBitmap`, starpceļu 64-bit `SNACK`, `ACK_FREQUENCY` mazināšana, `SkipSeq` iznīcināšana, `RELIABLE_STREAM` apvedceļš, mikrorēduanta beigu pakotu klonēšana un `on_datagram_bytes` nulles kopēšanas saņemšanas ceļš.
- [mpath-punch](./mpath-punch): divstabu konkurenta caursitšanas koordinācija un daudzu stratēģiju ieviešana, ar iebūvētu `DualStackProfile`, `PunchCoordinator` un Cone UDP (`0x0200`), simetriskā NAT prognozes frekvenču slaucīšanu (`0x0300`), TCP vienlaicīgās atvēršanas (`0x0400`) stratēģijas.
- [mpath-hio](./mpath-hio): `hio` bāzes vienerdala nulles kopēšanas asinhronā izpildes vide un pārsūtīšanas nesēji, nodrošina `SlabPage`, `LocalSlabPool`, grupēto saņemšanu un sūtīšanu un `UDP_SEGMENT` / `ECN_ECT0` atlaide, 4 līmeņu bitu karte `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` dinamisku karšu ceļu pievienošanu un mirušu ceļu sprādzlāgu atgūšanu ar `MpShardHandle`.
- [mpath-boot](./mpath-boot): atkārtoti izmantojamais divstabu 4 kanālu caursitšanas, UDP sacīkstes, TCP vienlaicīgās atvēršanas, karu agregācijas un klaidošanas uzsākšanas slānis, kas tieši pieejams augšslāņa rīkiem, piemēram, `msync` un `bbb`.
- [mpath-ssh](./mpath-ssh): `hio` bāzes iebūvēti realizēta asinhronā SSHv2 kontroles plāna kanāla, `ControlMsg` pārsūtīšana caur standarta plūsmu bez ārēja `ssh` procesa izveides.

### Lietotāja termināļi, sinhronizācijas motors un simulācijas paka

- [bbb-term](./bbb-term): bez izpildes vides atkarībām termināļa stāvokļa mašīna (VT rezolvents, Screen režģa atšķirību aprēķins, ANSI inkrementālā renderēšana un lokālā spekulatīvā atgriezeniskā motora).
- [bbb](./bbb): starpplatformu vairāku ceļu vājo tīkla interaktīvais terminālis un vienrindu komandu izpildes rīks, kombinē ar `mpath-boot` visu kanālu caursitšanu, `bbb-term` prognozes atgriezenisko un caurredzamu automātisko pārsavienošanu.
- [msync](./msync): FastCDC balstīts daļošanas, diapazona reziumu salīdzināšanas, nulles RTT inkrementālās tiešās pārsūtīšanas, `Rc<[ChunkMeta]>` un katrā kodolā SPSC `ComputePool`, adaptīva `zstd` caurlaides, SSH kontroles uzsākšanas, operētājsistēmas nejauši fiksētas daudzu portu pulka un atdalīta UDP/TCP konkurences vairāku ceļu augstas ātruma inkrementālās sinhronizācijas motora.
- [mpath-sim](./mpath-sim): deterministsks diskrēta notikumu tīkla simulācija, ISP token bucket ierobežojums, `ChannelData` atkārtota izmantošanas starpstationā `RelayLink`, 9 stāvokļu virtuālais NAT un galu-galā defektu injicēšana un NAT caursitšanas testa paka (`publish = false`).
