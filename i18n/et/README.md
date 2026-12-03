# Mitmeahelaline mitme kandevahendiga transpordi arhitektuur

`mpath` on iseseisev mitmeahelane transpordiprotokollipüstak, mis on suunatud platfvormidevahelistele sõlmetele, kus on kõrge latentsus, suur paketikadu ja nõrk arvutusvõime. Kasutab `hio` lõpuletoetavat/valmisolekupõhist ühtset asünkroonset juhtimist ja nullikopeerimist puferipakku, lahendades juhttasandi ühenduse loomise, NAT läbisõelauke lülitamise, mitme kandevahendiga saatmise ja vastuvõtu ning voogude kaupa ummikukontrolli äraarreteeritavateks crate peredeks.

## Moodulipiirid ja sõltuvus topoloogia

```mermaid
flowchart TD
  App["Ülemine rakendus või virtuaalvõrk"] --> Boot["mpath-boot (kahepila 4-kanaline auke lülitamine, STUN, TCP samaaegne avamine ja taaskasutusel juhendamine)"]
  Msync["msync (mitmeahelane inkrementaalne sünkroonimismootor ja käsurea)"] --> Boot
  Bbb["bbb (platfvormidevaheline mitmeahelane nõrga võrgu terminal, kohalik ennustamine ja tundeeta ühenduse taastamine)"] --> Boot
  Bbb --> BbbTerm["bbb-term (puhas olekumasin VT parsimine, erinevuste sünkroonimine ja kohalik ennustamine)"]
  Boot --> Hio["mpath-hio (hio nullikopeerimise ajam, UDP/TCP kandevahendid ja kokkupanekihtr)"]
  Boot --> Obfs["mpath-obfs (ihash põhine voogude segamine ja O(1) sessiooni demultipleximine)"]
  Boot --> Punch["mpath-punch (kahepila auke lülitamise strateegiad, DualStackProfile ja koordinaator)"]
  Boot --> PubIp["mpath-pubip (kahepila avaliku võrgu tundmine, BT IPv6 DHT ja võrgu jälgimine)"]
  Boot --> Ssh["mpath-ssh (hio sündmuspõhine SSHv2 juhtkanal)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (mitme allikaga DoH resolutsioon ja mürgitusevastane filtreerimine)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O mitmeahelane olekumasin)"]
  Hio --> Ctl["mpath-ctl (juhttasandi bootstrap ja ühtne signaaliline)"]
  Hio --> Punch
  Hio --> Link["mpath-link (liini aadressid ja AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion ja mitme strateegia statiiline loend)"]

  Sim["mpath-sim (publish=false diskreetne võrgusimulatsioon ja taaskasutatav relee)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Juhtkihi koordineerimine ja auke lülitamise voog

`mpath-ctl` sõltub ainult `mpath-codec`ist ja `thiserror`ist, ilma NAT klassifikatsiooniga, auke lülitamise strateegiaga või andmetasandiga seotud pole. Iga signaalitüüp on isoleeritud rootimisruumiga ühtse sõnumkülluse kaudu `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }`:

- `0x0000..=0x00FF`: sessiooni initsialiseerimine ja mitmeahelase metaandmete läbiaramine
- `0x0100..=0x01FF`: auke lülitamise võimekuse profiili vahetus ja mõlema otsa kokkupõrke vältimise koordineerimine
- `0x0200..=0x02FF`: Cone UDP mitme portaali koordineeritud auke lülitamise signaaliline
- `0x0300..=0x03FF`: sümmeetrilise NAT portaali ennustamine ja sageduse skannimise auke lülitamise signaaliline
- `0x0400..=0x04FF`: TCP samaaegse avamise koordineerimise signaaliline
- `0x8000..=0xFFFF`: kõrgemataseme teenuste kohandatud juhtimise laiendused

```mermaid
sequenceDiagram
  participant A as Sõlm A (mpath-hio / simulatsioon)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Sõlm B

  A->>Ctl: Juhtkanali loomine (SSH stdio / relee / otsene)
  Ctl-->>B: Kaussuunalise usaldusväärse juhtkanali loomine
  Note over A,B: Tagav rada on valmis, sessiooni saab luua RelayLink kaudu nulli ootusajaga

  par Etapp 1: Profiili vahetus ja rolli otsus (0x0100)
    A->>B: PunchProfile (NatType, kandidaat-aadressid, local_nonce)
    B->>A: PunchProfile (NatType, kandidaat-aadressid, remote_nonce)
  end
  Note over A,B: Kui mõlemad osapooled käivitavad samaaegselt auke lülitamise, siis `local_nonce > remote_nonce` olekuvaba reegel murdab kokkupõrke seisaku

  alt Otsese ühenduse tingimused on täidetud
    Note over A,B: 9x9 NAT maatriksi põhjal strateegia valik (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate koordineeritud ajastuse signaaliline
    B-->>A: PunchStrategy::respond vastus ja kohaliku sokli seotamine
    A<-->B: Sama käepidega paralleelne tundmine ja PunchPacket validatsioon
    Note over A,B: Nulli fd ümberlülitamisega `Vec<PunchedPath>` üleandmine mpath-core mitmeahelasele agregatsioonile
  else Sümmeetrilise müüri blokeerimine või raja aja lõpp tagasiandmine
    Note over A,B: Tagasiandmine ja musta nimekirja kaitse, RelayLink varutee säilitamine
  end
```

## Asünkroonne ja nullikopeerimise disain

- Lõpuletoetav omaniku ülekandmine: `AsyncLink<B: OwnedBuf>` tagasialdab puferi omaniku algse teena kaudu `send_to(dst, buf)` ja `recv_from(buf)`, koostöös `SlabPage` ja `LocalSlabPool`ga saavutades stabiilses olekus nulli laotijagamise. Linuxis lubatakse automaatselt `UDP_SEGMENT` hulgisaatmine, Windowsis ja macOS-is töötab õmbluta.
- Juhttasand ja andmetasand on lahtiühendatud: `ControlBootstrap` ja `ControlChannel` vastutavad ainult algse signaalilise ühenduse loomise ja seosteta sõnumite jagamise eest, kohanedes SSH stdio, relee, kohandatud transpordi või otsese ühenduse juhendamist.
- Sümmeetriline äraarreteeritav auke lülitamine: `PunchStrategy<B, H>` kapseldab ühtlasi aktiivse otsa `initiate` ja passiivse otsa `respond`. Cone, Sym (hulka EasyTier 84/25 sokli massiiv ja täiskorra LCG portaali purskemine) ning TCP samaaegne avamise strateegiad on kõik integreeritud `mpath-punch`i. `DualStackProfile` viib samaaegselt paralleelselt võistluse avaliku IPv4, avaliku IPv6, katte-/sisemvõrgu IPv4 (Tailscale / LAN) ja kattevõrgu IPv6 nelja sõltumatu kanali vahel; esimene tabamine loob sessiooni, ülejäänud kanalid lisatakse vabalt `HioMpPathAdder` kaudu. Raja MTU tuvastatakse IPv4 `1340->1472 B` ja IPv6/kattevõrgu `1200->1452 B` perekonna eristamisel, koostöös `dont_frag_ok` kaitsmega, `EMSGSIZE` nulli RTT kitsendamisega ja segavoogude musta augu tuvastusega vajadusel madalamale tasemele uuesti tundmiseks.
- Asünkroonne takistusteta mitmeahelane ja voogude kaupa ummikukontroll planeerimine: iga blokeeriv rada tühjendatakse sõltumatute TX ülesannete kaudu asünkroonselt, eemaldades aeglase raja järjekonna pea blokeerimise. `StreamClass` jaotab `Highspeed` (latentsuse gradient ja juhuslik paketikadu, trTCM kiiruse piiramise kohandumine uuesti tundmise avamiseks) kõrge läbitugevuse ja nõudmispõhisele voo, `Smooth` taustal sünkroonivoole ning ECF/BLEST heterogeenne RTT planeerimine väldib avaliku võrgu ja madala latentsuse tunneli segatud jooksmist, mis võib põhjustada ümberpaigutuse blokeerimist. `RELIABLE_STREAM` deklareerivad TCP alamradad vahelejätavad paketi taseme uuesti saatmise ja teisejärguse ummikukontrolli.

## Võrgusimulatsiooni valik ja sisseehitatud raamistik

Rusti levinud võrgusimulatsiooni lahenduste võrdlus on järgmine:

| Lahendus                 | Töömehhanism                                                                     | Rakenduskiht                                        | `hio` ja transpordi olekumasina sobivus                                                                                                                         |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Deterministlik virtuaalkell ja kombineeritavad järjekoad                         | UDP / QUIC protokollipüstak                         | Lähim lähenemine, kuid ei sobita muretult `AsyncLink<OwnedBuf>` ega mitmeahelast NAT maatriksit                                                                 |
| `turmoil`                | Püüab `tokio::net`i, süstib latentsust ja paketikadu                             | Tokio distribueeritud teenused                      | Seotud `tokio`ga, ei sobi sans-I/O ega `hio` jaoks                                                                                                              |
| `madsim`                 | Asendab Tokio ajami ning röövab kella ja juhusliku allika                        | Tokio klaasteri deterministlik test                 | Tugevalt seotud `tokio`ga, toob kaasa raske ajami seotuse                                                                                                       |
| `Linkem`                 | Linux `netns` ja tuuma `netem` virtuaalne võrgukaart                             | Linuxi tegeliku binääri musta kasti koormustest     | Sõltub Linuxi root õigustest, ei suuda macOS-is kohalikult millisekunditäpsusega taastada                                                                       |
| [mpath-sim](./mpath-sim) | Deterministlik diskreetse sündmuse kell, `LinkProfile` ja 9 oleku virtuaalne NAT | Protokollituum, auke lülitamise masin ja `hio` ajam | Nulli välise ajami sõltuvust, toetab 10 s jooksul millisekunditäpsusega kaugvõrgu paketikadu, ISP lipakasti kiiruse piiramist ja NAT auke lülitamise taastamist |

Simulatsioonipakk on `Cargo.toml`-is seadistatud `publish = false`. Probleemide puhul esmalt reprodutseeritakse ja parandatakse [mpath-sim](./mpath-sim) offline keskkonnas, seejärel tehakse mitme masina avaliku võrgu tegelik test.

## Moodulite nimekiri

Tööruum sisaldab 17 kõrge kohevõimega paki, täielikult lubatud null `Arc` / `Mutex` / aatommuutujad ja täielik `ihash` statiiline värav:

### Põhiliidesed ja protokollikiht

- [mpath-codec](./mpath-codec): binaarne kodeerija-dekodeerija, defineerib `Reader`i, `Writer`i, `Encode`i ja `Decode`i.
- [mpath-link](./mpath-link): ajamita seotud liini aadressi ja võimekuse bitide mudel, defineerib nullikopeerimise asünkroonse `AsyncLink<B: OwnedBuf>`i.
- [mpath-ctl](./mpath-ctl): lahtiühendatud juhttasandi ühenduse loomise ja signaalikanali abstraktsioon, defineerib `ControlBootstrap`i, `ControlChannel`i, `PeerEndpoint`i ja domeenikaupa `ControlMsg`i.
- [mpath-doh](./mpath-doh): `hio` põhine mitme allikaga RFC 8484 DoH resolver, sisseehitatud kodumaa- ja välismaa bootstrap IP valgenimekiri, hedžeerimiskonkurents ja mürgituse filtreerimine.
- [mpath-nat](./mpath-nat): 9 oleku `NatType` mudel, RFC 5389 STUN kodeerimine/dekodeerimine, `NatClassifier` ning NAT-PMP (RFC 6886) / PCP (RFC 6887) olekuvaba kodeerimine/dekodeerimine.
- [mpath-pubip](./mpath-pubip): kahepila avaliku IPv4 / IPv6 tundmine, kattevõrgu (Tailscale/WireGuard) aadresside eraldatud ekstraherimine, BT IPv6 Mainline DHT (BEP 32 / BEP 42) ja ülikooli peegelkütuse külm käivitamine, platfvormidevaheline ühenduse katkemise jälgimine ning tuumaüleine SPSC puhver.
- [mpath-obfs](./mpath-obfs): toetab superkiire `ihash` segamise pead (20 baiti) ja ühe läbimõõduga riistvaraline `AES-128/256-GCM` / `AEGIS-128L` AEAD (32 baiti), koos `O(1)` sessiooni demultipleximise ja `2048` bidi liuglaenu taasesitusevastase kaitsega.

### Ummikukontroll, tuum, auke lülitamine ja ajamikiht

- [mpath-cc](./mpath-cc): mitme strateegia statiiline loend ummikukontrolli mootor (`Congestion` tõstab jagatud `CoreState`i, hõlmab `Highspeed`, `Smooth`, `Balanced`, `Fixed` strateegiaid ning sood lülitamist).
- [mpath-core](./mpath-core): puhas sans-I/O mitmeahelane ARQ olekumasin, pakub sõltumatut paketi numbriruumi, `FlightRing` fikseeritud pikkusega ringikujulist lennuloleku jälgimist, liugbitkaart `RecvBitmap`, mitmeahelast 64-biti `SNACK`, `ACK_FREQUENCY` sageduse alandamine, `SkipSeq` kõrvaldamine, `RELIABLE_STREAM` välteteekond, mikroredundantsus saba paketi kloonimine ja `on_datagram_bytes` nullikopeerimise vastuvõturett.
- [mpath-punch](./mpath-punch): kahepila paralleelne auke lülitamise koordineerimine ja mitme strateegia rakendus, sisseehitatud `DualStackProfile`, `PunchCoordinator` ning Cone UDP (`0x0200`), sümmeetrilise NAT ennustav sageduse skannimine (`0x0300`), TCP samaaegne avamine (`0x0400`) strateegiad.
- [mpath-hio](./mpath-hio): `hio` põhine ühetuumne nullikopeerimise asünkroonne ajam ja transpordikandevahendid, pakub `SlabPage`, `LocalSlabPool`, massiivse saatmise/vastuvõtu ja `UDP_SEGMENT` / `ECN_ECT0` offloadingu, 4 astme bitkaart `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` dünaamiline soe raja lisamine, surnud rajade pesade taastamine ja `MpShardHandle`.
- [mpath-boot](./mpath-boot): taaskasutatav kahepila 4-kanaline auke lülitamine, UDP konkurents, TCP samaaegne avamine, soe agregatsioon ja roovimine juhendamise kiht, mis võimaldab `msync`il ja `bbb`l ning muudel kõrgematasemel tööriistadel otse ühineda.
- [mpath-ssh](./mpath-ssh): `hio` sündmuspõhine asünkroonne SSHv2 juhttasandi kanal, mis suudab edastada `ControlMsg`i standardvoodel ilma välist `ssh` protsessi käivitamata.

### Rakendusterminalid, sünkroonimismootor ja simulatsioonipakid

- [bbb-term](./bbb-term): ajamita sõltuvusteta terminali olekumasin (VT parser, Screen võrgu erinevuste arvutus, ANSI inkrementaalne renderdamine ja kohalik oletuslik tagasisidemootor).
- [bbb](./bbb): platfvormidevaheline mitmeahelane nõrga võrgu interaktiivne terminal ja ühe rida käskude täitmise tööriist, kombineerides `mpath-boot` kõigi kanalite auke lülitamise, `bbb-term` ennustava tagasisidega ja tundeeta automaatse ühenduse taastamisega.
- [msync](./msync): FastCDC blokimisel põhinev, vahemiku kokkuvõtte võrdlemise, nulli RTT inkrementaalse otsese edasisekeldamise, `Rc<[ChunkMeta]>` ja tuuma kaupa SPSC `ComputePool`, kohanduv `zstd` läbipääsu, SSH juhttasandi bootstrapi, operatsioonisüsteemi juhusliku fikseeritud mitme portaali paki ja UDP/TCP paralleelsuse lahtiühendamisega mitmeahelane kiire inkrementaalne sünkroonimismootor.
- [mpath-sim](./mpath-sim): deterministlik diskreetse sündmuse võrgusimulatsioon, ISP lipakasti kiiruse piiramine, `ChannelData` taaskasutusel relee `RelayLink`, 9 oleku virtuaalne NAT ja lõpust-lõpuni rikke süstimine ning NAT auke lülitamise testpakk (`publish = false`).
