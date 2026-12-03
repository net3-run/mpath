# Archdeulu trosglwyddo lluos-lwybr a lluos-garwr

Mae `mpath` yn stack protocolau trosglwyddo lluos-lwybr annibynnol ar gyfer nodiannau croes-llywodraeth sy'n profi oediad uchel, colli phecyn uchel a phŵer gyfrifiadu gwan; mae'n defnyddio `hio` gyda chymhwyso adwaith unedig (cwblhau/paratoi) a phŵl bwyffio dim-copi, gan datgysylltu gosod cysylltiad wyneb rheoli, taro mewn NAT, derbyn/ganwilio lluos-garwr a rheoli cyswllt yn ôl llif i deulu crate alluochedig.

## Ffiniau meini a thopolg dibyniaeth

```mermaid
flowchart TD
  App["Gweithgaredd uwch neu rhwydwaith rhithwir"] --> Boot["mpath-boot (taro 4 sianel stack dwyol, STUN, agor TCP ar yr un pryd a llywodraethu aildefnyddio)"]
  Msync["msync (injyn syncrhonio cynyddol lluos-lwybr a llinell gorchymyn)"] --> Boot
  Bbb["bbb (diweddyn lluos-lwybr rhwydwaith gwan croes-llywodraeth, rhagfynegi lleol a chysylltu adfeiliedig heb wib)"] --> Boot
  Bbb --> BbbTerm["bbb-term (dadansoddi VT masin cyflwr pur, syncrhonio gwahaniaeth a rhagfynegi lleol)"]
  Boot --> Hio["mpath-hio (amgylchedd gweithredol dim-copi hio, garwyr UDP/TCP a haen gyfuni)"]
  Boot --> Obfs["mpath-obfs (cymhlethu llif seiliedig ar ihash a dad-aildefnyddio sesiwn O(1))"]
  Boot --> Punch["mpath-punch (strategem taro stack dwyol, DualStackProfile a chydraddedydd)"]
  Boot --> PubIp["mpath-pubip (archwilio rhwydwaith cyhoeddus stack dwyol, BT IPv6 DHT a gwrando ar y rhwydwaith)"]
  Boot --> Ssh["mpath-ssh (sianel rheoli SSHv2 hio brofion)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (dadansoddi DoH lluos-fynhonnell a hidlo gwrth-dal)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (masin cyflwr lluos-lwybr sans-I/O)"]
  Hio --> Ctl["mpath-ctl (lywodraethu rheoli a sianel unedig)"]
  Hio --> Punch
  Hio --> Link["mpath-link (cyfeiriadau cyswllt a AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion a rhestr statig lluos-strategem)"]

  Sim["mpath-sim (publish=false, simulad rhwydwaith arwahan a relay aildefnyddio)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Cydraddiad haen rheoli a llif trawnd taro mewn

Mae `mpath-ctl` yn dibynnu ar `mpath-codec` a `thiserror` yn unig, heb gysylltu â dosbarthiad NAT, strategem taro neu haen data. Mae pob math o arwydd sianel wedi'i wahaniaethu mewn amgylchyn neges unedig `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` i waharddod gofod rhwydweithio:

- `0x0000..=0x00FF`: paratoi sesiwn a negodyddion metaisgwydd lluos-lwybr
- `0x0100..=0x01FF`: cyfnewid proffil gallu taro a chydraddio gwrth-dwrp dau ben
- `0x0200..=0x02FF`: arwydd sianel taro cydweithredol Cone UDP lluos-borton
- `0x0300..=0x03FF`: arwydd sianel rhagfynegi bortiau NAT symudig a tharo sgwn frewnd
- `0x0400..=0x04FF`: arwydd sianel cydraddio agor TCP ar yr un pryd
- `0x8000..=0xFFFF`: ehangu rheoli personol busnes uwch

```mermaid
sequenceDiagram
  participant A as Nod A (mpath-hio / simiwleiddio)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Nod B

  A->>Ctl: Paratoi sianel rheoli (SSH stdio / relay / cysylltu uniongyrchol)
  Ctl-->>B: Sefydlu sianel rheoli dwy-llwybr dibynadwy
  Note over A,B: Llwybr gwarant parod, gellir sefydlu sesiwn drwy RelayLink heb aros

  par Cam 1: Cyfnewid proffil a phenderfynu rôl (0x0100)
    A->>B: PunchProfile (NatType, cyfeiriadau amgueddig, local_nonce)
    B->>A: PunchProfile (NatType, cyfeiriadau amgueddig, remote_nonce)
  end
  Note over A,B: Pan fo'r ddwy ochr yn dechrau taro ar yr un pryd, torri ataliad gwrth-dwrp yn ddi-gyflwr yn ôl local_nonce > remote_nonce

  alt Os cael cyflwr cysylltu uniongyrchol
    Note over A,B: Dewis strategem yn ôl matrics NAT 9x9 (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: Arwydd sianel cymhathiant amserol PunchStrategy::initiate
    B-->>A: Ymateb PunchStrategy::respond a chysylltu socket lleol
    A<-->B: Archwilio cydlynnar ar yr un llawdrwy a dilysu PunchPacket
    Note over A,B: Symud Vec<PunchedPath> i gasglu lluos-lwybr mpath-core heb newid fd
  else Gwynllon wal symudig neu oroesi llwybr dros amser
    Note over A,B: Mynd i oroesi a chynnal rhestr wen, cadw RelayLink fel llwybr cefndir
  end
```

## Dyluniad adwaith a dim-copi

- Trosglwyddiaeth eiddo cwblhau: mae `AsyncLink<B: OwnedBuf>` yn dychwelyd eiddo'r bwyffyn ar y llwybr gwreiddiol drwy `send_to(dst, buf)` a `recv_from(buf)`, gyda `SlabPage` a `LocalSlabPool` i gyflawni dim-dosbarthu stribed sefydlog, yn galluogi `UDP_SEGMENT` yn awtomatig ar Linux ar gyfer masnach mawr, ac yn rhedeg yn llyfn ar Windows a macOS.
- Datgysylltu wyneb rheoli a haen data: `ControlBootstrap` a `ControlChannel` yn gyfrifol am paratoi arwydd sianel cychwynnol a dosbarthu negesau heb gysylltu, yn addasu at SSH stdio, relay, trosglwyddo personol neu llywodraethu cysylltu uniongyrchol.
- Taro alluochedig cyfatebol: mae `PunchStrategy<B, H>` yn casglu'r gweithredwyr `initiate` a `respond` mewn un ffordd, ac mae strategemau Cone, Sym (gan gynnwys araeu socket EasyTier 84/25 a pheiriant LCG cyfres cyflawn) ac agor TCP ar yr un pryd wedi eu hychwanegu at `mpath-punch`; mae `DualStackProfile` yn rhwystro ar yr un pryd ar bedwar sianel annibynnol: rhwydwaith cyhoeddus IPv4, rhwydwaith cyhoeddus IPv6, rhwydwaith gorweddol/mewnol IPv4 (Tailscale / LAN) a rhwydwaith gorweddol IPv6; y sianel gyntaf sy'n llwyddo sy'n sefydlu sesiwn, a'r sianelau eraill yn cael eu casglu'n hot ar-lein drwy `HioMpPathAdder`; mae MTU llwybr yn defnyddio archwilio gwahanu teulu IPv4 `1340->1472 B` a IPv6/rhwydwaith gorweddol `1200->1452 B`, gyda gwarchod `dont_frag_ok`, lledwyrddio RTT sero `EMSGSIZE` a chanfod llwyn du llif cymysg i wanhau a heilio ar gyfaint.
- Llwys-lwybr adwaith heb rhyddiwedd a sefydlu cyswllt yn ôl llif: mae pob llwybr rhyddol yn cael ei wasgu'n adwaith gan dascyn TX annibynnol, gan ddileu rhyddiwedd pen ciw llwybr araf; mae `StreamClass` yn ganiatáu `Highspeed` i lifiau trothwydd uchel a gofyn ar ddatganiad (datgysylltu graddiant oedi a cholli phecyn ar hap, gollwng trTCM i ailarchwilio), yn ganiatáu `Smooth` i lifiau syncrhonio cefndir, gyda ECF/BLEST sefydlu RTT anghyffredin i osgoi cymysgu rhwydwaith cyhoeddus a thyneli oedi isel sy'n achosi ataliad ail-drefnu; mae is-lwybrau TCP sy'n datgan `RELIABLE_STREAM` yn anghyffredin ailddosbarthu lefel phecyn a rheoli cyswllt eilraddol.

## Dewis simulad rhwydwaith a fframwaith mewnol

Cymhariaeth o ddulliau simulad rhwydwaith cyffredin yn Rust fel a ganlyn:

| Dull                     | Mecanwaith gweithredu                                                     | Haen berthnasol                                 | Addasrwydd gyda `hio` a masin cyflwr trosglwyddo                                                                                                                            |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Cloc rhithwir bennedig a chwioedd cyfunadwy                               | Stack protocolau UDP / QUIC                     | Y deall sydd ag atgof fwyaf tebyg, ond heb addasu brofion i `AsyncLink<OwnedBuf>` a matrics NAT lluos-lwybr                                                                 |
| `turmoil`                | Rhwymo `tokio::net` i chwistrell oediad a cholli phecyn                   | Gwasanaethau dosbarthol Tokio                   | Wedi'i benderferu at `tokio`, heb addasu at sans-I/O a `hio`                                                                                                                |
| `madsim`                 | Amnewid amgylchedd gweithredol Tokio a rhwystro cloc a ffynhonnell ar hap | Prawd bennedig grŵp Tokio                       | Yn gysylltiedig yn gryf â `tokio`, yn cyflwyno cyfathrebu amgylchedd gweithredol traws                                                                                      |
| `Linkem`                 | `netns` Linux a gerdyn rhwydwaith rhithwir `netem` craidd                 | Prawf llwyddiant phecyn du biner goionlog Linux | Yn dibynnu ar bŵer gwreiddiol Linux, gall dim ailgreadu ar raddfa milisenni'n lleol ar macOS                                                                                |
| [mpath-sim](./mpath-sim) | Cloc digwyddiadau arwahan bennedig, `LinkProfile` a NAT rhithwir 9 cyflwr | Craidd protocolau, peiriant taro a chyrru `hio` | Dim dibyniaeth allanol ar amgylchedd gweithredol, yn cefnogi ailgreadu ar raddfa milisenni o fewn 10s ar gyfer colli phecyn llwybr eang, cyfyngu tocyn bocs ISP a tharo NAT |

Mae'r pecyn simulad wedi'i osod gyda `publish = false` yn `Cargo.toml`; dylir ailgreadu a chatâu broblemau yn gyntaf yn offline yn [mpath-sim](./mpath-sim), yna gwneud prawf goionlog rhwydwaith cyhoeddus lluos fecrin.

## Rhestr meini

Mae'r gorsaf yn cynnwys 17 pecyn uchel gyfuni, gan gynnwys dim `Arc` / `Mutex` / newidynnau atomig ac egor statig `ihash` cyfan:

### Rhyngwynebau sylfaenol a haen protocolau

- [mpath-codec](./mpath-codec): codiadur datgodiad binaryddol, yn diffinio `Reader`, `Writer`, `Encode` a `Decode`.
- [mpath-link](./mpath-link): model cyfeiriadau cyswllt a bitiau gallu heb gysylltu amgylchedd gweithredol, yn diffinio `AsyncLink<B: OwnedBuf>` adwaith dim-copi.
- [mpath-ctl](./mpath-ctl): hychyd gosod cysylltiad wyneb rheoli a sianel arwydd sianel datgysylltiedig, yn diffinio `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` a `ControlMsg` wedi'i rhannu yn ardaloedd.
- [mpath-doh](./mpath-doh): dadansoddydd DoH RFC 8484 lluos-fynhonnell seiliedig ar `hio`, gyda rhestr wen IP llywodraethu mewnol a rhyngwladol, rasio heddychu a hidlo gwrth-dal yn wneuthurol.
- [mpath-nat](./mpath-nat): model `NatType` 9 cyflwr, codiadur/datgodiad STUN RFC 5389, `NatClassifier` a chodiadur/datgodiad di-gyflwr NAT-PMP (RFC 6886) / PCP (RFC 6887).
- [mpath-pubip](./mpath-pubip): archwilio rhwydwaith cyhoeddus stack dwyol IPv4 / IPv6, tynnu cyfeiriadau o reilffyrdd gwahanu rhwydwaith gorweddol (Tailscale/WireGuard), cychwyn oer DHT Mainline BT IPv6 (BEP 32 / BEP 42) ac ystafelloedd adnabod prifysgol, gwrando ar ddigwyddiadau torri cysylltu croes-llywodraeth a chreidiad SPSC croes-llinio.
- [mpath-obfs](./mpath-obfs): yn cefnogi pen cymhleth `ihash` cyflym (20 bit) a AEAD un-tro `AES-128/256-GCM` / `AEGIS-128L` gweithredol (32 bit), gyda dad-aildefnyddio sesiwn `O(1)` a gorchudd llithro `2048` bit yn erbyn ail-gyflwyno.

### Haen rheoli cyswllt, craidd, taro mewn a gweithredol

- [mpath-cc](./mpath-cc): injyn rheoli cyswllt lluos-strategem ar restr statig (`Congestion` yn cynnal `CoreState` wedi'i rhannu, gan gynnwys strategemau `Highspeed`, `Smooth`, `Balanced`, `Fixed` a newid hot).
- [mpath-core](./mpath-core): masin cyflwr ARQ lluos-lwybr sans-I/O pur, yn darparu gofod rhifau pecyn annibynnol, olrhain ardaith cylchol sefydlog `FlightRing`, bitmap llithro `RecvBitmap`, `SNACK` 64-bit crwn-llwybr, lleihau amlder `ACK_FREQUENCY`, dyledu `SkipSeq`, osgoedd `RELIABLE_STREAM`, clonio phecyn gwnell micro-dyflenwi a llwybr derbyn dim-copi `on_datagram_bytes`.
- [mpath-punch](./mpath-punch): cydraddio taro mewn stack dwyol cydlynnar a chynlluniau lluos-strategem, gan gynnwys `DualStackProfile`, `PunchCoordinator` a strategemau Cone UDP (`0x0200`), rhagfynegi sgwn frewnd NAT symudig (`0x0300`) ac agor TCP ar yr un pryd (`0x0400`).
- [mpath-hio](./mpath-hio): amgylchedd gweithredol un-llinell dim-copi adwaith a garwyr trosglwyddo seiliedig ar `hio`, gan ddarparu `SlabPage`, `LocalSlabPool`, derbyn/ganwilio bach a ddatgyrchuo `UDP_SEGMENT` / `ECN_ECT0`, wheel amser bitmap 4 lefel `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` llwybr ychwanegu dynod hot, ailbrynu slotiau llwybr marw a `MpShardHandle`.
- [mpath-boot](./mpath-boot): haen llywodraeth aildefnyddiol o ddatgynhesu 4 sianel stack dwyol, rasio UDP, agor TCP ar yr un pryd, casglu hot a pharatoi gweithgaredd croes-llywodraeth, ar gyfer cysylltu uniongyrchol o feddalwedd uwch fel `msync` a `bbb`.
- [mpath-ssh](./mpath-ssh): sianel wyneb rheoli SSHv2 adwaith wedi'i ddyfosi'n brofion ar `hio`, yn gallu trosglwyddo `ControlMsg` trwy flws safonol heb gynhyrchu broses `ssh` allanol.

### Diweddynion gweithgaredd, injyn syncrhonio a phaecyn simulad

- [bbb-term](./bbb-term): masin cyflwr diweddyn heb dibyniaeth ar amgylchedd gweithredol (dadansoddydd VT, cyfrifiad gwahaniaeth gridd Screen, darlledu cynyddol ANSI a injyn adleoli rhagfynegi lleol).
- [bbb](./bbb): diweddyn rhyngweithio lluos-lwybr rhwydwaith gwan croes-llywodraeth a thwll gweithredu gorchymyn llinell sengl, gan gyfuno taro mewn pob sianel `mpath-boot`, adleoli rhagfynegi `bbb-term` a chysylltu adfeiliedig awtomatig heb wib.
- [msync](./msync): injyn syncrhonio cynyddol lluos-lwybr cyflym sy'n defnyddio blocio FastCDC, cymhariaeth crynodebau amred, trosglwyddo cynyddol dim RTT, `Rc<[ChunkMeta]>` a `ComputePool` SPSC ymhob llinell, trylediad zstd addasol, llywodraethu SSH rheoli, pŵl lluos-borton arosol ar hap ar yr OS a chysylltiant UDP/TCP cydlynnar datgysylltiedig.
- [mpath-sim](./mpath-sim): pecyn profi simulad rhwydwaith digwyddiadau arwahan bennedig, cyfyngu tocyn bocs ISP, relay aildefnyddio `ChannelData` `RelayLink`, NAT rhithwir 9 cyflwr a chynnwys gwall o ben i ben a phrawf taro NAT (`publish = false`).
