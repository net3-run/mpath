# Daugiakeliamų kanalų perdavimo architektūra

`mpath` – nepriklausomas daugiakeliamas perdavimo protokolo stekas, skirtas didelės vėlavimo, didelės paketų metimo ir mažos galiakėčių tarptinkliniams mazgams, naudoja `hio` užbaigiamąjį/paruoštumo vieningą asinchroninį variklį ir nulio kopijavimo buferių baseiną, atskiria valdymo plano jungimąsi, NAT perforavimą, daugiakanalų siuntimą/gavimą ir srauto perkrovos kontrolę į išimtinas crate šeimas.

## Modulių ribos ir priklausomybių topologija

```mermaid
flowchart TD
  App["Aukštesnio lygmens programos ar virtualūs tinklai"] --> Boot["mpath-boot (dual-stack 4 kanalo NAT perforavimas, STUN, TCP sinchronizuotas atidarymas ir pakartotinis naudojimas)"]
  Msync["msync (daušiakeliamas inkrementinis sinchronizavimo variklis ir komandų eilutė)"] --> Boot
  Bbb["bbb (tarptinklinis daugiakeliamas silpno tinklelio terminalas, lokalios prognozės ir nematoma perkūrimimas)"] --> Boot
  Bbb --> BbbTerm["bbb-term (grynas būsenos automatas VT skaitymas, skirtumų sinchronizavimas ir lokalios prognozės)"]
  Boot --> Hio["mpath-hio (hio nulio kopijavimo vykdyklas, UDP/TCP nešikliai ir surinkimo sluoksnis)"]
  Boot --> Obfs["mpath-obfs (iš ihash pagrįstas srauto maskavimas ir O(1) sesijų demultiplekšavimas)"]
  Boot --> Punch["mpath-punch (dual-stack perforavimo strategijos, DualStackProfile ir koordinatorius)"]
  Boot --> PubIp["mpath-pubip (dual-stack viešojo IP tyrimas, BT IPv6 DHT ir tinklo stebėjimas)"]
  Boot --> Ssh["mpath-ssh (grynas hio SSHv2 valdymo kanalas)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (daugišaltinis DoH sprendimas ir apsinuodijimo filtravimas)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O daugiakeliamas būsenos automatas)"]
  Hio --> Ctl["mpath-ctl (valdymo paleidimas ir vienodas signalizavimas)"]
  Hio --> Punch
  Hio --> Link["mpath-link (nuostolių adresai ir AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion ir daugiaprogų statinis sąrašas)"]

  Sim["mpath-sim (publish=false diskrečių tinklo modeliavimas ir pakartotinis naudojimo tarpininkavimas)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Valdymo sluoksnio koordinavimas ir perforavimo procesas

`mpath-ctl` priklauso tik nuo `mpath-codec` ir `thiserror`, nėra susijęs su NAT klasifikacija, perforavimo strategijomis ar duomenų planu. Viso tipo signalizavimas izoliuojamas vieningoje žinučių apvalkale `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }`:

- `0x0000..=0x00FF`: sesijos inicializavimas ir daugiakelio metaduomenų derinimas
- `0x0100..=0x01FF`: perforavimo gebėjimo profilio mainai ir dvipusis prieštaravimo koordinavimas
- `0x0200..=0x02FF`: Cone UDP daugiporto koordinuotas perforavimo signalizavimas
- `0x0300..=0x03FF`: simetrinio NAT porto prognozavimas ir dažnių skenavimo perforavimo signalizavimas
- `0x0400..=0x04FF`: TCP sinchronizuoto atidarymo koordinavimo signalizavimas
- `0x8000..=0xFFFF`: aukštesnio lygmens verslo pritaikytas valdymo plėtinys

```mermaid
sequenceDiagram
  participant A as Mazgas A (mpath-hio / modeliavimas)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Mazgas B

  A->>Ctl: Valdymo kanalo jungimas (SSH stdio / tarpininkas / tiesioginis)
  Ctl-->>B: Dviejų krypties patikimo valdymo kanalo sukūrimas
  Note over A,B: Pagrindinis kelias paruoštas, sesiją galima sukurti per RelayLink be laukimo

  par Fazė 1: profilio mainai ir vaidmenų sprendimas (0x0100)
    A->>B: PunchProfile (NatType, kandidatiniai adresai, local_nonce)
    B->>A: PunchProfile (NatType, kandidatiniai adresai, remote_nonce)
  end
  Note over A,B: Kai abi pusės vienu metu pradeda perforavimą, be būsenos lūžta prieštaravimas pagal local_nonce > remote_nonce

  alt Tiesioginio jungimo sąlygos tenkinamos
    Note over A,B: Strategija pasirenkama pagal 9x9 NAT matricą (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate koordinuotas laiko signalizavimas
    B-->>A: PunchStrategy::respond atsakas ir lokalaus lizdo sujungimas
    A<-->B: Tas pats rankenėlės konkuozus tyrimas ir PunchPacket patikra
    Note over A,B: Nulio fd perjungimas – Vec<PunchedPath> perduodama mpath-core daugiakeliui agregavimui
  else Simetrinės sienos blokas ar kelio laiko viršijimo atitraukimas
    Note over A,B: Praleidimo ir juodojo sąrašo apsauga, paliekamas RelayLink atsarginis kelias
  end
```

## Asinchroninis ir nulio kopijavimo dizainas

- Užbaigiamas savininkumo perdavimas: `AsyncLink<B: OwnedBuf>` per `send_to(dst, buf)` ir `recv_from(buf)` grąžina buferio savininkumą, kartu su `SlabPage` ir `LocalSlabPool` pasiekia stabilų nulio krūties priskyrimą, Linux'e automatiškai įjungia `UDP_SEGMENT` masinį siuntimą, Windows ir macOS veikia bešviestiškai.
- Valdymo ir duomenų planų atskyrimas: `ControlBootstrap` ir `ControlChannel` atsako tik už pradinį signalizavimo jungimąsi ir nesuderintą žinučių platinimą, pritaikytas SSH stdio, tarpininkavimui, pritaikytam perdavimui ar tiesioginiam paleidimui.
- Simetrinis išimamasis perforavimas: `PunchStrategy<B, H>` vienodai supakuoja aktyviojo galūnės `initiate` ir pasyviojo galūnės `respond`, Cone, Sym (įskaitant EasyTier 84/25 lizdų masyvą ir pilno ciklo LCG porto purškimą) ir TCP sinchronizuoto atidarymo strategijos visos integruotos į `mpath-punch`; `DualStackProfile` vienu metu konkuruoja per keturis nepriklausamus kanalus: viešasis IPv4, viešasis IPv6, apvalkalų/tarptinklinis IPv4 (Tailscale / LAN) ir apvalkalų IPv6, pirmasis sėkmingas jungimas sukuria sesiją, likusius kanalus `HioMpPathAdder` karštai agreguoja; kelio MTU naudoja IPv4 `1340->1472 B` ir IPv6/apvalkalų `1200->1452 B` šeimų skirtingus tyrimus, kartu su `dont_frag_ok` apsauga, `EMSGSIZE` nulio RTT viršutinės ribos mažinimu ir mišrių srautų juodosios skylės detekcija, pagal poreikį mažina ir pakartotinai tiria.
- Asinchroninis neblokavantis daugiakeliamas ir srauto perkrovos tvarka: kiekvienas blokuojantis kelias ištuštintas atskiru TX užduotimi asinchroniškai, pašalinamas lėto kelio pirmojo galūnės blokavimas; `StreamClass` didelio pralaidumo ir peržiūros srautams priskiria `Highspeed` (vėlavimo gradientas ir atsitiktinio paketų metimo atskyrimas, trTCM apribojimo adaptacinis atsakymas), foniniams sinchronizavimo srautams priskiria `Smooth`, kartu su ECF/BLEST skirtingo RTT tvarkymu, išvengiama viešojo ir mažo vėlavimo tunelio maišymo, sukeliančio pakartotinio išdėstymo blokavimą; TCP subkeliai, deklaravę `RELIABLE_STREAM`, praleidžia paketų pakartojimą ir antrinę perkrovos kontrolę.

## Tinklo modeliavimo pasirinkimas ir įtaisytas rėmas

Dažniausiai Ruste naudojami tinklo modeliavimo sprendimai palyginti žemiau:

| Sprendimas               | Veikimo mechanizmas                                                                 | Pritaikymo lygmuo                                          | Suderinamumas su `hio` ir perdavimo būsenos automatuoju                                                                                                                     |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Deterministinis virtualus laikrodis ir sudaromos eilutės                            | UDP / QUIC protokolo stekai                                | Artimiausias požiūris, bet natūraliai nepritaikytas `AsyncLink<OwnedBuf>` ir daugiakelio NAT matricai                                                                       |
| `turmoil`                | Interseguoja `tokio::net` vėlavimo ir metimo įterpimas                              | Tokio išplatinti servisos                                  | Prisiimta prie `tokio`, netinka sans-I/O ir `hio`                                                                                                                           |
| `madsim`                 | Pakeičia Tokio vykdyklą ir perima laikrodį bei atsitiktinį šaltinį                  | Tokio klasterio deterministiniai testai                    | Stipriai prisirišta prie `tokio`, sukelia sunkų vykdyklo derinį                                                                                                             |
| `Linkem`                 | Linux `netns` ir branduolio `netem` virtuali tinklo kortelė                         | Linux realių binaryjų juodosios dėžios spaudiniai          | Priklauso nuo Linux root teisių, negalima lokalios milisekundės lygio atkartojimo macOS                                                                                     |
| [mpath-sim](./mpath-sim) | Deterministinis diskrečių įvykio laikrodis, `LinkProfile` ir 9 būsenų virtualus NAT | Protokolo branduolys, perforavimo mašina ir `hio` variklis | Nuli išorinių vykdyklo priklausomybių, palaiko milisekundės lygio atkartojimą per 10 s plačiojo tinklelio paketų metimo, ISP žetono bokštelio apribojimo ir NAT perforavimo |

Modeliavimo pakete `Cargo.toml` nustatyta `publish = false`, problemos pirmiausia atkartojamos ir taisomos [mpath-sim](./mpath-sim) offline, tada atliekamas daugiamazgio viešojo tinklelio testavimas.

## Modulių sąrašas

Darbų erdvėje yra 17 aukštos koherencingo paketai, visiškai įjungta nulis `Arc` / `Mutex` / atominių kintamųjų ir visi `ihash` statiniai vartai:

### Pagrindiniai sąveikos ir protoklo sluoksniai

- [mpath-codec](./mpath-codec): dvejetainis kodavimo/dekodavimo modulis, apibrėžia `Reader`, `Writer`, `Encode` ir `Decode`.
- [mpath-link](./mpath-link): vykdyklo nepriklausomi nuostolių adresai ir gebėjimo bitų modelis, apibrėžia nulio kopijavimo asinchroninį `AsyncLink<B: OwnedBuf>`.
- [mpath-ctl](./mpath-ctl): atskirtas valdymo plano jungimosi ir signalizavimo kanalo abstrakcija, apibrėžia `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` ir sritymis skirstytą `ControlMsg`.
- [mpath-doh](./mpath-doh): iš `hio` pagrįstas daugišaltinis RFC 8484 DoH sprendiklis, su įtaisytu tarptautiniu ir vietiniu vadovo IP baltąju sąrašu, konkuoziniu lenktynių ir apsinuodijimo filtravimu.
- [mpath-nat](./mpath-nat): 9 būsenų `NatType` modelis, RFC 5389 STUN kodavimas/dekodavimas, `NatClassifier` ir NAT-PMP (RFC 6886) / PCP (RFC 6887) be būsenos kodavimas/dekodavimas.
- [mpath-pubip](./mpath-pubip): dual-stack viešojo IPv4 / IPv6 tyrimas, apvalkalų tinklų (Tailscale/WireGuard) adreso dalijimas, BT IPv6 Mainline DHT (BEP 32 / BEP 42) ir universitetinių veidrodžių šaltinis, tarptinklinis atjungimo įvykio stebėjimas ir tarpbranduolinis SPSC kešas.
- [mpath-obfs](./mpath-obfs): palaiko greitą `ihash` maskavimo antraštinę dalį (20 baitų) ir vieno praleidimo hardware `AES-128/256-GCM` / `AEGIS-128L` AEAD (32 baitai), kartu su `O(1)` sesijų demultiplekšavimu ir `2048` bitų slenkiančiuoju langelio pakartojimo prevencija.

### Perkrovos kontrolė, branduolys, perforavimas ir vykdyklas

- [mpath-cc](./mpath-cc): daugiaprogų statinio sąrašo perkrovos kontrolės variklis (`Congestion` pakelia bendrą `CoreState`, apima `Highspeed`, `Smooth`, `Balanced`, `Fixed` strategijas bei karštą perjungimą).
- [mpath-core](./mpath-core): grynas sans-I/O daugiakeliamas ARQ būsenos automatas, teikia nepriklausomą paketo numerio erdvę, `FlightRing` pastovaus ilgio apskritimo in-flight sekimą, slenkančią bitų matrica `RecvBitmap`, tarpkelio 64-bitų `SNACK`, `ACK_FREQUENCY` dažnio sumažinimą, `SkipSeq` baigtį, `RELIABLE_STREAM` aplinkinį kelią, mikrodubliuojamą baigiamojo paketo kopijavimą ir `on_datagram_bytes` nulio kopijavimo gavimo kelią.
- [mpath-punch](./mpath-punch): dual-stack konkuozinio perforavimo koordinavimas ir daugiaprogų įgyvendinimas, su įtaisytu `DualStackProfile`, `PunchCoordinator` bei Cone UDP (`0x0200`), simetrinio NAT prognozuojamo dažnių skenavimo (`0x0300`), TCP sinchronizuoto atidarymo (`0x0400`) strategijomis.
- [mpath-hio](./mpath-hio): iš `hio` pagrįstas vieno branduolio nulio kopijavimo asinchroninis vykdyklas ir perdavimo nešikliai, teikia `SlabPage`, `LocalSlabPool`, masinį siuntimą/gavimą su `UDP_SEGMENT` / `ECN_ECT0` išpalaipinimu, 4 lygių bitų matricos `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` dinaminis karšto kelio pridėjimas ir mirusio kelio vietos atstatymas su `MpShardHandle`.
- [mpath-boot](./mpath-boot): pakartotinai naudojamas dual-stack 4 kanalo perforavimas, UDP konkuozavimas, TCP sinchronizuotas atidarymas, karštos agregacijos ir klajojimo paleidimo sluoksnis, skirtas tiesiogiai prijungti `msync` ir `bbb` aukštesniems įrankiams.
- [mpath-ssh](./mpath-ssh): iš `hio` natūraliai įgyvendintas asinchroninis SSHv2 valdymo plano kanalas, nereikalaujant atskiro `ssh` proceso, per standartines srautas perduoda `ControlMsg`.

### Programos terminalai, sinchronizavimo varikliai ir modelio paketai

- [bbb-term](./bbb-term): vykdyklo nepriklausomas terminalo būsenos automatas (VT skaityklas, ekrano tinklelio skirtumų skaičiavimas, ANSI inkrementinis atvaizdavimas ir lokalios spekulatyvios atvaizdavimo variklis).
- [bbb](./bbb): tarptinklinis daugiakeliamas silpno tinklelio interaktyvus terminalas ir vienos eilutės komandų vykdymo įrankis, su `mpath-boot` visų kanalų perforavimu, `bbb-term` prognozuojamu atvaizdavimu ir besiliais automatiniais perkūrimais.
- [msync](./msync): iš FastCDC dalijimo, diapazono santraukos palyginimo, nulio RTT inkrementinio tiesioginio pastūmavimo, `Rc<[ChunkMeta]>` ir kiekvieno branduolio SPSC `ComputePool`, adaptinio `zstd` skaidraus perdavimo, SSH valdymo paleidimo, OS atsitiktinių fiksuotų daugiporto baseino ir atskirto UDP/TCP konkurencijos daugiakeliamas didelio greičio inkrementinis sinchronizavimo variklis.
- [mpath-sim](./mpath-sim): deterministinis diskrečių įvykio tinklo modeliavimas, ISP žetono bokštelio apribojimas, `ChannelData` pakartotinio naudojimo tarpininkavimas `RelayLink`, 9 būsenų virtualus NAT ir galūnės-prie-galūnės gedimo įterpimas bei NAT perforavimo testo paketas (`publish = false`).
