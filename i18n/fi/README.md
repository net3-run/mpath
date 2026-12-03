# Monipoluritieinen, monialustainen siirtoarkkitehtuuri

`mpath` on itsenäinen monipoluritieinen siirtoprotokollan stacks, suunniteltu korkean viiveen, korkean pakkauksen menetyksen ja heikon laskentakyvyn alustoitsisten solmujen käyttöön. Arkkitehtuurissa käytetään `hio`-ajuripohjaista valmius-/valmistelevia asynkronia kuljetusta ja nollakopioitavan välimuistipoolia, jolloin hallintatasojen yhdistäminen, NAT-aukkoporaus, monikantainen lähetys ja vastaanotto sekä virtauskohtainen pullotusvalvonta on eristetty irtosäädettäväksi crate-perheeksi.

## Moduulirajat ja riippuvuustopologia

```mermaid
flowchart TD
  App["Ylötason sovellus tai virtuaaliverkko"] --> Boot["mpath-boot (kaksoistason 4-aukion aukkoporaus, STUN, TCP:n samanaikainen avaaminen ja uudelleenkäyttöohjaus)"]
  Msync["msync (monipoluritieinen lisäyksenkäsittelyn synkronointimoottori ja komentorivi)"] --> Boot
  Bbb["bbb (alustoitsinen monipoluritieinen heikon verkon pääte, paikallinen ennustaminen ja tuntematon uudelleenyhteyden muodostus)"] --> Boot
  Bbb --> BbbTerm["bbb-term (puhdas tilakkone VT:tulkinta, diffsynkronointi ja paikallinen ennustaminen)"]
  Boot --> Hio["mpath-hio (hio nollakopiointi-runtime, UDP/TCP-kantajat ja kokoonpanokerros)"]
  Boot --> Obfs["mpath-obfs (ihash-pohjainen virtaussekoitus ja O(1) istunnon demux)"]
  Boot --> Punch["mpath-punch (kaksoistason aukkoporausstrategiat, DualStackProfile ja koordinaattori)"]
  Boot --> PubIp["mpath-pubip (kaksoistason julkisen verkon tunnistus, BT IPv6 DHT ja verkkovalvonta)"]
  Boot --> Ssh["mpath-ssh (natiivi hio SSHv2 hallintakanava)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (monilähteinen DoH-resoluutio ja myrkytysvalvonta)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O monipoluritieinen tilakkone)"]
  Hio --> Ctl["mpath-ctl (hallintaohtaaminen ja yhdenmukainen signalointi)"]
  Hio --> Punch
  Hio --> Link["mpath-link (linkkien osoitteet ja AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion ja monistrateginen staattinen luku)"]

  Sim["mpath-sim (publish=false diskreetin verkon simulaatio ja uudelleenkäyttöreleen siirto)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Hallintakerroksen koordinaatio ja aukkoporausprosessi

`mpath-ctl` riippuu ainoastaan `mpath-codec`:sta ja `thiserror`:sta eikä kytky NAT:n luokitteluun, aukkoporausstrategioihin tai datakerrokseen. Kaikki signaalit reititetään eristettyyn välitilaan yhdenmukaisen viestipakkausohjeen `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` kautta:

- `0x0000..=0x00FF`: Istunnon alustus ja monipoluritieisten metatietojen neuvottelu
- `0x0100..=0x01FF`: Aukkoporauksen kykyprofiilien vaihto ja kummankin päässä tapahtuva törmäksen eston koordinaatio
- `0x0200..=0x02FF`: Cone UDP -monipuolinen yhteinen aukkoporaus signalointi
- `0x0300..=0x03FF`: Symmetrisen NAT-portin ennustaminen ja taajuuden skannaus aukkoporauksen signalointi
- `0x0400..=0x04FF`: TCP:n samanaikaisen avaamisen koordinaatiosignalointi
- `0x8000..=0xFFFF`: Ylötason sovellusten mukautetut hallintaliitännät

```mermaid
sequenceDiagram
  participant A as Solmu A (mpath-hio / simulaatio)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Solmu B

  A->>Ctl: Hallintakanavan muodostus (SSH stdio / relays / suorayhteys)
  Ctl-->>B: Kaksisuuntaisen luotettavan hallintakanavan muodostus
  Note over A,B: Varmistava reitti valmis, istunto voidaan aloittaa RelayLinkillä ilman viivettä

  par Vaihe 1: Profiilien vaihto ja roolien ratkaisu (0x0100)
    A->>B: PunchProfile (NatType, ehdokasosoitteet, local_nonce)
    B->>A: PunchProfile (NatType, ehdokasosoitteet, remote_nonce)
  end
  Note over A,B: Kun molemmat puolet käynnistävät aukkoporauksen samanaikaisesti, törmäksen eston solmuri ratkaistaan tilattomasti ehdolla local_nonce > remote_nonce

  alt Suorayhteyden ehdot täyttyvät
    Note over A,B: Strategia valitaan 9x9 NAT-matriisin mukaan (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate yhteinen ajoitussignalointi
    B-->>A: PunchStrategy::respond vastaus ja paikallisen soketin sitominen
    A<-->B: Samaa käsitettä käyttävä yhdensuuntainen palautustarkistus ja PunchPacket -validointi
    Note over A,B: Nolla fd-vaihto, Vec<PunchedPath> luovutetaan mpath-core -monipoluritieiselle aggregoinnille
  else Symmetrinen muuribrokkautuminen tai reitin aikakatkaisu vetäytyminen
    Note over A,B: Siirrytään vetäytymis- ja mustan listan suojaan, RelayLink varmareitti säilyy
  end
```

## Asynkroninen ja nollakopiointisuunnittelu

- Valmiuspohjainen omistuksen siirto: `AsyncLink<B: OwnedBuf>` palauttaa pufrin omistuksen alkuperäistä reittiä pitkin `send_to(dst, buf)`- ja `recv_from(buf)`-kutsujen kautta; yhdistettynä `SlabPage`en ja `LocalSlabPool`iin toteuttaa vakaassa tilassa nollaheapin allokoinnit. Linuxissa `UDP_SEGMENT`-eräys otetaan automaattisesti käyttöön, ja toimii saumattomasti myös Windowsissa ja macOS:ssä.
- Hallintakerroksen ja datakerroksen irtosäädö: `ControlBootstrap` ja `ControlChannel` hoitavat ainoastaan alustavan signaloinnin yhdistämisen ja kytkemättömän viestien jakelun, soveltuville SSH stdiolle, relaysille, mukautetuille siirrolla tai suorayhteyden ohjaukselle.
- Symmetrinen irtosäädettävä aukkoporaus: `PunchStrategy<B, H>` kapsuloa yksilinjaa aktiivisen puolen `initiate` ja passiivisen puolen `respond`, Cone, Sym (sisälleen EasyTier 84/25 socket-kaari ja koko syklin LCG-portin suihke) ja TCP:n samanaikainen avaus strategiat yhdistettynä `mpath-punch` -pakiin; `DualStackProfile` kilpailee samanaikaisesti julkisen IPv4, julkisen IPv6, overlay-LAN IPv4 (Tailscale / LAN) ja overlay IPv6 neljällä erillaisellä kanavalla, ensimmäinen osuma aloittaa istunnon, loput kanavat liitetään online-lämminaggregoinnilla `HioMpPathAdder` kautta; reitin MTU käyttää IPv4 `1340->1472 B` ja IPv6/overlay `1200->1452 B` perheen erottavaa tunnistusta, yhdistettynä `dont_frag_ok` -suojelun, `EMSGSIZE` nolla RTT ylärajan kutistumisen ja sekoitetun virran nollapisteen havainnin mukaiseen porrastettuun uudentunnistukseen.
- Asynkroninen ei-blokkautuva monipoluritieinen ja virtauskohtainen pullotushakemiss: Jokainen blokkautuva rehti tyhjennetään itsenäisellä TX-tehtävällä asynkronisesti, poistaen hitaan reitin häiriötön häiriö; `StreamClass` osoittaa suuren läpäisykyvyn ja toisen pyynnön virtaukselle `Highspeed` (viiveen gradientin ja satunnaisten pakkauksen menetyksen irtosäädö, trTCM -rajoituksen mukautuva lukituksen poisto uudentunnistukseen), taustan synkronointivirtaukselle `Smooth`, yhdistettynä ECF/BLEST epähomogeenin RTT -sulkemisen välttämään julkisen verkon ja matalan viiveen tunnelin sekaajon aiheuttamaa uudelleenjärjestelyhäiriötä; `RELIABLE_STREAM` määritellyt TCP-alareitit ohittaa pakkauksen tason uudelleenlähetyksen ja toisen pullotusvalvonnan.

## Verkkosimulaation valinta ja sisäänrakennettu kehykset

Rustiin tyypillisten verkkosimulaatioratkaisujen vertailu:

| Ratkaisu                 | Toimintamekanismi                                                                            | Sovellustaso                                             | `hio`:n ja siirto-tilakoneen soveltuvuus                                                                                                                                    |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Deterministinen virtuaalikello ja yhdisteltävät jonot                                        | UDP / QUIC -protokollan stacks                           | Lähestyy eniten ajatustasoa, mutta ei natiivisesti sovellu `AsyncLink<OwnedBuf>`:lle eikä monipoluritieiselle NAT-matriisille                                               |
| `turmoil`                | `tokio::net` -interceptoinnin kautta viiveen ja pakkauksen menetyksen injektio               | Tokio-jakelutetut palvelut                               | Sidottu `tokio`:on, ei sovellu sans-I/O:lle eikä `hio`:lle                                                                                                                  |
| `madsim`                 | Tokio-runtimen korvaaminen sekä kellon ja satunnaislähden ottaminen haltuunsa                | Tokio-klusterin deterministinen testaus                  | Vahvasti sidottu `tokio`:on, tuo voimakkaan runtime-riippuvuuden                                                                                                            |
| `Linkem`                 | Linux `netns` ja ydin `netem` virtuaalinen verkkokortti                                      | Linuxin oikean binäärin mustan laatikon kuormitustestaus | Vaatii Linux root-oikeudet, ei voi toistaa millitason tarkuudella paikallisesti macOS:ssä                                                                                   |
| [mpath-sim](./mpath-sim) | Deterministinen diskreettien tapahtumien kello, `LinkProfile` ja 9-tilainen virtuaalinen NAT | Protokollaydin, aukkoporaus ja `hio`-ajuri               | Nolla ulkoinen runtime-riippuvuus, tuki millitason toistolle leveäkaistan pakkauksen menetykselle, ISP-token bucket -rajoitukselle ja NAT-aukkojen poraukselle 10 s sisällä |

Simulaatiopakissa `Cargo.toml`:ssä asetetaan `publish = false`; ongelmat toistetaan ja korjataan ensin offline-tilassa [mpath-sim](./mpath-sim):ssä, ja sen jälkeen tehdään monen koneen julkisen verkon kenttätestaus.

## Moduulilista

Työalue sisältää 17 erittäin koherentti pakettia, joissa kaikki `Arc` / `Mutex` / atomimuuttujat on poistettu ja täysi `ihash` -staattinen portti on käytössä:

### Perusliittymät ja protokollakerros

- [mpath-codec](./mpath-codec): Binäärikoodaus-/merkkausmoduuli, määrittelee `Reader`, `Writer`, `Encode` ja `Decode`.
- [mpath-link](./mpath-link): Runtime-riippumaton linkkien osoitteiden ja kykybittien malli, määrittelee nollakopiointi-asynkronisen `AsyncLink<B: OwnedBuf>`.
- [mpath-ctl](./mpath-ctl): Irtosäädetty hallintakerroksen yhdistämisen ja signalointikanavan abstraktio, määrittelee `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` ja alueten `ControlMsg`.
- [mpath-doh](./mpath-doh): `hio`-pohjainen monilähteinen RFC 8484 DoH-resolver, sisältää kansainvälisen ja kotimaisen ohjaus-IP-valkolistat, hedge-ratinaisen kilpailun ja myrkytysvalvonnan.
- [mpath-nat](./mpath-nat): 9-tilainen `NatType`-malli, RFC 5389 STUN koodaus-/merkkausmoduuli, `NatClassifier` sekä NAT-PMP (RFC 6886) / PCP (RFC 6887) tilaton koodaus-/merkkausmoduuli.
- [mpath-pubip](./mpath-pubip): Kaksoistason julkisen IPv4 / IPv6 tunnistus, overlay-verkon (Tailscale/WireGuard) osoitteiden raiteittain erottelu, BT IPv6 Mainline DHT (BEP 32 / BEP 42) ja yliopistolajien peilien kylmäkäynnistys, alustoitsinen katkosilmoituksen valvonta ja ydinten välinen SPSC-välimuisti.
- [mpath-obfs](./mpath-obfs): Tukee erittäin nopeaa `ihash`-sekoituspäätettä (20 tavua) ja yhden kerran alhaisen tason `AES-128/256-GCM` / `AEGIS-128L` AEAD:ta (32 tavua), yhdistettynä `O(1)` istunnon demux ja `2048` bittisen liukuvalikon uudelleensijoituksen estoon.

### Pullotusvalvonta, ydin, aukkoporaus ja runtime-kerros

- [mpath-cc](./mpath-cc): Monistrateginen staattinen luku pullotusvalvontamoottori (`Congestion` nostaa jaettua `CoreState`:ta, kattaa `Highspeed`, `Smooth`, `Balanced`, `Fixed` strategiat sekä lämminkäyttö).
- [mpath-core](./mpath-core): Puhtaan sans-I/O monipoluritieinen ARQ-tilakkone, tarjoaa itsenäisen pakkauksen numeroavaruuden, `FlightRing` kiinteän pituisen renkaan reitin seurantaa, liukuvan bittikartan `RecvBitmap`, reittien välinen 64-bittinen `SNACK`, `ACK_FREQUENCY` tiheyden lasken, `SkipSeq` eläkeikäistymisen, `RELIABLE_STREAM` ohitusradan, mikrokopiovan peräpakkauksen klooonin ja `on_datagram_bytes` nollakopiointivastaanottopolun.
- [mpath-punch](./mpath-punch): Kaksoistason samanaikainen aukkoporauksen koordinaatio ja monistrateginen toteutus, sisältää `DualStackProfile`, `PunchCoordinator` sekä Cone UDP (`0x0200`), symmetrinen NAT ennustava taajuudenskanauksen (`0x0300`), TCP:n samanaikaisen avaamisen (`0x0400`) strategiat.
- [mpath-hio](./mpath-hio): `hio`-pohjainen ydin nollakopiointi-asynkroninen runtime ja siirrokanta, tarjoaa `SlabPage`, `LocalSlabPool`, erätyydyksen ja -vastaanoton `UDP_SEGMENT` / `ECN_ECT0` offloading, 4-tason bittikartan `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` dynaaminen lämpimän lisäysreitin ja kuolleen reitin slotin palautuksen sekä `MpShardHandle`.
- [mpath-boot](./mpath-boot): Uudelleenkäytettävä kaksoistason 4-aukion aukkoporaus, UDP-kilpailu, TCP:n samanaikainen avaus, lämpimän aggregoinnin ja roaming-ohjauksen taso, jota `msync` ja `bbb` ym. ylötason työkalut voivat käyttää suoraan.
- [mpath-ssh](./mpath-ssh): `hio`-pohjainen natiivin toteutuksen asynkroninen SSHv2 hallintakanava, joka siirtää `ControlMsg` stdiokanavien kautta ilman ulkoisen `ssh`-prosessin käynnistämistä.

### Sovelluspäätteet, synkronointimoottori ja simulaatiopakit

- [bbb-term](./bbb-term): Runtime-riippumaton päätteiden tilakkone (VT-tulkitsija, Screen-grid diff-laskenta, ANSI inkrementaalinen renderöinti ja paikallinen spekulatiivinen echon moottori).
- [bbb](./bbb): Alustoitsinen monipoluritieinen heikon verkon interaktiivinen pääte ja yksirivikomentojen suoritus työkalu, yhdistettynä `mpath-boot`-kaikkien kanavien aukkoporaukseen, `bbb-term`-ennakoivaan kaikuun ja saumattomaan automaattiseen uudelleenyhteeseen.
- [msync](./msync): FastCDC-jaottelun, alueiden tiivisteen vertailun, nolla RTT inkrementaalisen suorapolun, `Rc<[ChunkMeta]>` ja ydintä kohden SPSC `ComputePool`:n, mukautuvan `zstd` läpinäkyvän siirron, SSH-hallintaohtaamisen, käyttöjärjestelmän satunnaisesti varattujen monipuolen porttipoolin ja irtosäädetyt UDP/TCP samanaikaisuuden perustuvaa monipoluritieistä korkean nopeuden inkrementaalisen synkronoinnin moottoria.
- [mpath-sim](./mpath-sim): Deterministinen diskreettien tapahtumien verkon simulaatio, ISP-token bucket -rajoitus, `ChannelData` uudelleenkäyttö relays `RelayLink`, 9-tilainen virtuaalinen NAT sekä päästä päähän virheiden injektio ja NAT-aukkojen porauksen testipaketti (`publish = false`).
