# Többszempontos, többhordozós továbbítási architektúra

`mpath` egy nagy késleltetésre, magas csomagvesztésre és gyenge számítási kapacitású, platformfüggetlen csomópontokra épített, önálló többszempontos továbbítási protokollcsomag. A `hio` befejezés-alapú/készenléti egységes aszinkron meghajtását és nulldolgozásos puffertartályát használja, és a vezérlési réteg kapcsolatfelépítését, a NAT-tűrés-punch-ot, a többhordozós adás-fogást és az áram szerinti torlódásvezérlést csatolható crate-családdá oldja szét.

## Modulszerek és függőségi topológia

```mermaid
flowchart TD
  App["Felső rétegű alkalmazás vagy virtuális hálózat"] --> Boot["mpath-boot (kétcsomagozatú 4 csatornás punch, STUN, TCP egyidejű megnyitása és újrafelhasználási bootstrap)"]
  Msync["msync (többszempontos inkrementális szinkronizációs motor és parancssori felület)"] --> Boot
  Bbb["bbb (platformfüggetlen, többszempontos gyenge hálózati terminál, helyi predikció és zökkenőmentes újrakapcsolódás)"] --> Boot
  Bbb --> BbbTerm["bbb-term (tisztán állapotgépes VT-elemzés, differencia-szinkronizálás és helyi predikció)"]
  Boot --> Hio["mpath-hio (hio nulldolgozásos futtatókörnyezet, UDP/TCP hordozó és összeszerelési réteg)"]
  Boot --> Obfs["mpath-obfs (ihash-alapú áramfeloldás és O(1) munkamenet-demultiplexing)"]
  Boot --> Punch["mpath-punch (kétcsomagozatú punch-stratégia, DualStackProfile és koordinátor)"]
  Boot --> PubIp["mpath-pubip (kétcsomagozatú nyilvános hálózati felderítés, BT IPv6 DHT és hálózati figyelő)"]
  Boot --> Ssh["mpath-ssh (natív hio SSHv2 vezérlőcsatorna)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (többforrásos DoH-namefeloldás és mérgezés-szűrő)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O többszempontos állapotgép)"]
  Hio --> Ctl["mpath-ctl (vezérlési bootstrap és egységes jelzés)"]
  Hio --> Punch
  Hio --> Link["mpath-link (linkcímek és AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion és többstratégiás statikus enum)"]

  Sim["mpath-sim (publish=false diszkrét hálózatszimuláció és újrafelhasználási relé)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Vezérlő réteg koordinációja és punch-folyamat

`mpath-ctl` kizárólag a `mpath-codec` és a `thiserror` függőségekre épül, és nem kötődik a NAT-típosztályozáshoz, a punch-stratégiákhoz vagy az adatrethez. A jelzési típusok az egységes üzenetburkolat `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` révén elszigetelt útválasztási teret használnak:

- `0x0000..=0x00FF`: munkamenet-inicializálás és többszempontos metaadat-egyeztetés
- `0x0100..=0x01FF`: punch-képességi profilcsere és mindkét vég közötti ütközés-elhárítási koordináció
- `0x0200..=0x02FF`: Cone UDP többportos koordinált punch-jelzés
- `0x0300..=0x03FF`: szimmetrikus NAT portpredikció és sáv-keresős punch-jelzés
- `0x0400..=0x04FF`: TCP egyidejű megnyitás koordinálási jelzése
- `0x8000..=0xFFFF`: felső rétegű alkalmazás egyedi vezérlési kiterjesztése

```mermaid
sequenceDiagram
  participant A as A csomópont (mpath-hio / szimuláció)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as B csomópont

  A->>Ctl: vezérlőcsatorna felépítése (SSH stdio / relé / közvetlen kapcsolat)
  Ctl-->>B: kétkarátos megbízható vezérlőcsatorna felállítása
  Note over A,B: a tartalék útvonal elérhető, RelayLink-en keresztül várakozás nélkül kezdeményezhető munkamenet

  par 1. fázis: profilcsere és szerep-elhatarozás (0x0100)
    A->>B: PunchProfile (NatType, jelölt címek, local_nonce)
    B->>A: PunchProfile (NatType, jelölt címek, remote_nonce)
  end
  Note over A,B: ha mindkét fél egyszerre kezdi a punch-ot, a local_nonce > remote_nonce állapotmentes szabály tör meg az ütközés-elhárítási állócsapát

  alt közvetlen kapcsolat feltételei teljesülnek
    Note over A,B: 9×9 NAT-mátrix alapján választ stratégia (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate koordinált időzített jelzés
    B-->>A: PunchStrategy::respond válasz és helyi socket-kötés
    A<-->B: azonos leíráson párhuzamos felderítés és PunchPacket-ellenőrzés
    Note over A,B: nulla fd-váltással továbbítja a Vec<PunchedPath>-t az mpath-core többszempontos aggregációjába
  else szimmetrikus fal elzárja, vagy útvonal-időtúllépés miatti hátrálás
    Note over A,B: hátrálási és feketelistás védelem indul, a RelayLink tartalék útvonal megmarad
  end
```

## Aszinkron és nulldolgozásos tervezés

- Befejezés-alapú tulajdonjog-átadás: az `AsyncLink<B: OwnedBuf>` a `send_to(dst, buf)` és a `recv_from(buf)` segítségével visszaforgatja a puffertulajdonjogot; a `SlabPage` és a `LocalSlabPool` együttdolgozásával állandó állapotú, null heap-allokációs működést biztosít. Linuxon automatikusan engedélyezi az `UDP_SEGMENT` tömeges kezelését, Windows és macOS alatt pedig zökkenőmentesen fut.
- Vezérlési és adaréteg szétválasztása: a `ControlBootstrap` és a `ControlChannel` kizárólag az induló jelzési kapcsolatot és a csatolás-mentes üzenetroutelazást látja el; SSH stdio, relé, egyedi továbbítás vagy közvetlen bootstrap beállításokra is illeszthető.
- Szimmetrikus, moduláris punch: a `PunchStrategy<B, H>` egységesen csomagolja a kezdeményező oldali `initiate`-t és a fogadó oldali `respond`-ot; a Cone, a Sym (EasyTier 84/25 socket-mátrix és teljes ciklusú LCG port-szóróval) és a TCP egyidejű megnyitás stratégia mind az `mpath-punch` csomagba integrálva van. A `DualStackProfile` egyszerre versenyez a nyilvános IPv4-en, nyilvános IPv6-on, overlay/belső IPv4-en (Tailscale / LAN) és overlay IPv6-on négy független csatorna között; az első találat azonnal munkamenetet hoz létre, a többi csatornát pedig a `HioMpPathAdder` online, forró aggregálja. Az útvonal-MTU-felderítés az IPv4 `1340->1472 B` és az IPv6/overlay `1200->1452 B` szakra külön-külön végez felderítést, a `dont_frag_ok` védelemmel, az `EMSGSIZE` nulla RTT-ös felső határ-szűkítéssel és a vegyes áram fekete lyuk detektálásával szükség esetén fokozatosan újrafelderít.
- Aszinkron, nem blokkolóblokkoló többszempontos és áram szerinti torlódás-ütemezése: minden blokkoló útvonalat független TX-feladat aszinkron módon ürít ki, így eliminálva a lassú útvonalak queue-head blokkolását. A `StreamClass` a nagy átereszképességű és on-demand áramokhoz `Highspeed`-eket rendelt (késleltetés-gradiens és véletlen csomagvesztés szétválasztva, trTCM sebességkorlát-alkalmazkodó újfelderítés-eltapasztalás), a háttér-szinkron áramokhoz `Smooth`-ot; az ECF/BLEST inhomogén RTT-ütemezéssel elkerüli, hogy a nyilvános hálózat és az alacsony késleltetésű alagút vegyes futása újrarendezési blokkolást váltson ki. A `RELIABLE_STREAM`-et deklaráló TCP-alszempontok átugorják a csomagszintű újraküldést és a másodlagos torlódásvezérlést.

## Hálózatszimulációs opciók és beépített keretrendszer

A Rustban gyakori hálózatszimulációs megoldások összehasonlítása:

| Megoldás                 | Működési elv                                                                     | Alkalmazási szint                             | Illeszkedés az `hio`-val és a továbbítási állapotgéppel                                                                                                                      |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | determinisztikus virtuális óra és komponálható sorok                             | UDP / QUIC protokollcsomag                    | legközelebbi megközelítés, de nem natívan illeszkedik az `AsyncLink<OwnedBuf>`-hez és a többszempontos NAT-mátrixhoz                                                         |
| `turmoil`                | a `tokio::net` interceplelése, késleltetés és csomagvesztés bejelentése          | Tokio elosztott szolgáltatók                  | a `tokio`-ra kötött, nem alkalmazható sans-I/O és `hio` esetén                                                                                                               |
| `madsim`                 | a Tokio futtatókörnyezet felváltása és óra/szemvényforrás elrablása              | Tokio kluster determinisztikus tesztek        | szorosan kötve a `tokio`-hoz, súlyos futtatókörnyzeti csatolást von be                                                                                                       |
| `Linkem`                 | Linux `netns` és kernel `netem` virtuális hálózati kártya                        | Linux tényleges bináris fekete doboz terhelés | Linux root jogra épül, nem reprodukálható macOS alatt helyileg milliszecundum pontossággal                                                                                   |
| [mpath-sim](./mpath-sim) | determinisztikus diszkrét esemény óra, `LinkProfile` és 9 állapotú virtuális NAT | protokollmag, punch-motor és `hio` meghajtó   | nulla külső futtatókörnyzeti függőség, 10 mp-en belül milliszecundum pontossággal reprodukálható távhálózati csomagvesztés, ISP token bucket sebességkorlátozás és NAT punch |

A szimulációs csomag a `Cargo.toml`-ban `publish = false` beállítással rendelkezik; a hibákat először [mpath-sim](./mpath-sim)ban offline-módban reproduktálják és javítják, majd többgépes nyilvános hálózati mérést végeznek.

## Modulsor

A munkaterület 17 magas koherenciájú csomagot tartalmaz, teljesen nulla `Arc` / `Mutex` / atomi változóval és teljes `ihash` statikus kapukkal:

### Alap interfészek és protokollréteg

- [mpath-codec](./mpath-codec): bináris kódoló/dekódoló, definiálja a `Reader`-t, `Writer`-t, `Encode`-t és `Decode`-t.
- [mpath-link](./mpath-link): futtatókörnyezeti csatolás-mentes linkcím és képességi bittérkép modell, definiálja a nulldolgozásos aszinkron `AsyncLink<B: OwnedBuf>`-t.
- [mpath-ctl](./mpath-ctl): szétválasztott vezérlési réteg kapcsolatfelépítés és jelzési csatorna absztrakció, definiálja a `ControlBootstrap`-ot, `ControlChannel`-t, `PeerEndpoint`-t és tartományonkénti `ControlMsg`-ot.
- [mpath-doh](./mpath-doh): `hio`-alapú, többforrásos RFC 8484 DoH-namefeloldó, beépített hazai és külföldi bootstrap IP-fehőlistával, fedezeti verseny-futtatással és mérgezés-szűréssel.
- [mpath-nat](./mpath-nat): 9 állapotú `NatType` modell, RFC 5389 STUN kódolása/dekódolása, `NatClassifier`, valamint NAT-PMP (RFC 6886) / PCP (RFC 6887) állapotmentes kódolása/dekódolása.
- [mpath-pubip](./mpath-pubip): kétcsomagozatú nyilvános IPv4 / IPv6 felderítés, overlay-hálózat (Tailscale/WireGuard) cím-sávok kinyerése, BT IPv6 Mainline DHT (BEP 32 / BEP 42) és oktatási tükör hidegindítása, platformfüggetlen lekapcsolódási eseményfigyelő és magonkénti SPSC puffer.
- [mpath-obfs](./mpath-obfs): ultra-gyors `ihash` ofuszción-fejlécet (20 bájt) és egyszálas hardveres `AES-128/256-GCM` / `AEGIS-128L` AEAD-t (32 bájt) támogat, `O(1)` munkamenet-demultiplexinggel és `2048` bites csúszó ablakú replayvédelemmel.

### Torlódásvezérlés, kernel, punch és futtatókörnyezeti réteg

- [mpath-cc](./mpath-cc): többstratégiás statikus enum torlódásvezérlő motor (a `Congestion` megosztja a `CoreState`-ot, `Highspeed`, `Smooth`, `Balanced`, `Fixed` stratégiákkal és forróváltással).
- [mpath-core](./mpath-core): tiszta sans-I/O többszempontos ARQ állapotgép, független csomagazonosító-térrel, `FlightRing` fixhosszú gyűrűs in-flight követéssel, csúszó bittérképes `RecvBitmap`-mel, útvonalon átívelő 64-bites `SNACK`-kal, `ACK_FREQUENCY` frekvenciacsökkentéssel, `SkipSeq` levonullassal, `RELIABLE_STREAM` mellőzési útvonallal, mikroredundáns far csomag-klónolással és `on_datagram_bytes` nulldolgozásos fogadási útvonallal.
- [mpath-punch](./mpath-punch): kétcsomagozatú párhuzamos punch-koordináció és többstratégiás megvalósítás, beépített `DualStackProfile`, `PunchCoordinator`, valamint Cone UDP (`0x0200`), szimmetrikus NAT prediktív sáv-keresés (`0x0300`) és TCP egyidejű megnyitás (`0x0400`) stratégiákkal.
- [mpath-hio](./mpath-hio): `hio`-alapú, egymagos nulldolgozásos aszinkron futtatókörnyezet és továbbítási hordozó, `SlabPage`, `LocalSlabPool`, tömeges adás-fogás és `UDP_SEGMENT` / `ECN_ECT0` offload, 4 szintű bittérképes `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` dinamikus forró útvonal-összeállítás, elhalt útvonal slot-visszanyerés és `MpShardHandle` biztosításával.
- [mpath-boot](./mpath-boot): újrafelhasználható, kétcsomagozatú 4 csatornás punch, UDP-verseny, TCP egyidejű megnyitás, forró aggregáció és vándorlási bootstrap réteg, amely közvetlenül csatlakoztatható az `msync` és `bbb` felső rétegű eszközökhöz.
- [mpath-ssh](./mpath-ssh): `hio`-natív aszinkron SSHv2 vezérlési rétegű csatorna, amely külső `ssh`-folyamat lefuttatása nélkül továbbítja a `ControlMsg`-eket standard stream-en keresztül.

### Alkalmazási terminál, szinkronizációs motor és szimulációs csomag

- [bbb-term](./bbb-term): futtatókörnyezet-függőségmentes terminál-állapotgép (VT-elemző, Screen rács-differencia-számítás, ANSI inkrementális renderelés és helyi spekulatív echo motor).
- [bbb](./bbb): platformfüggetlen, többszempontos gyenge hálózati interaktív terminál és egysoros parancsfuttató eszköz, `mpath-boot` teljes csatornás punch-vel, `bbb-term` prediktív echo-val és zökkenőmentes automatikus újrakapcsolódással.
- [msync](./msync): FastCDC-csapolás, tartományi digest-összehasonlítás, nulla RTT inkrementális közvetlen tolmítás, `Rc<[ChunkMeta]>` és magonkénti SPSC `ComputePool`, alkalmazkodó `zstd` áteresztés, SSH vezérlési bootstrap, operációs rendszer véletlen rögzített többportos medence és szétválasztott UDP/TCP párhuzamosság alapú, gyors, többszempontos inkrementális szinkronizációs motor.
- [mpath-sim](./mpath-sim): determinisztikus diszkrét eseményhálózati szimuláció, ISP token bucket sebességkorlátozás, `ChannelData` újrafelhasználási relé `RelayLink`, 9 állapotú virtuális NAT és végponttól végpontig hiba-beinjekció és NAT punch tesztcsoport (`publish = false`).
