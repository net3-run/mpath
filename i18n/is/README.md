# Flervegas- og fjölflutningsmiðla flutningsarkitektúr

`mpath` er sjálfstæður flervegasflutningsprótotölustakkur fyrir krós-platförunóður með háum skammti, mikilli pakkauppgeislun og veikri vinnugetu, sem notar `hio` fullkomnum/klárum ásynkronum stýrslum og nóttalausan búfupóll, og losar stjórnflötubindingu, NAT-gatagerð, fjölflutningsmiðla sendi/þögu og straumþrengslestjórnun í stökkt crate-ætt.

## Modulsstæðir og hástsóttöfologí

```mermaid
flowchart TD
  App["Ytri forrit eða myndbundin net"] --> Boot["mpath-boot (tvöfaldur staki, 4-geisla gatagerð, STUN, samstund TCP opnun og endurnýtingarleiðsla)"]
  Msync["msync (flervegas aukastíga samhæfingaregnið og skipanalínua)"] --> Boot
  Bbb["bbb (krós-platförun flervegas veikaneta, staðbundin spá og óvitund samtektn)"] --> Boot
  Bbb --> BbbTerm["bbb-term (hreint stöðumálavél VT-greining, munasamhæfing og staðbundin spá)"]
  Boot --> Hio["mpath-hio (hio nóttalaust keyrslutíma, UDP/TCP ferlar og smíðunarhlutur)"]
  Boot --> Obfs["mpath-obfs (ihash-smiðjaður straumhvörf og O(1) samningaafgreining)"]
  Boot --> Punch["mpath-punch (tvöfaldur staki gatagerðarstefna, DualStackProfile og samræmingarstýri)"]
  Boot --> PubIp["mpath-pubip (tvöfaldur staki alnet rannsókn, BT IPv6 DHT og netvörðun)"]
  Boot --> Ssh["mpath-ssh (upprunalegur hio SSHv2 stjórngeisli)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (fjölskipta DoH leysti og óhreininda síur)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O flervegas stöðumálavél)"]
  Hio --> Ctl["mpath-ctl (stjórnleiðsla og samstillt merki)"]
  Hio --> Punch
  Hio --> Link["mpath-link (tengislið netfangur og AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion og fleirstefnu stöðug eintal)"]

  Sim["mpath-sim (publish=false skrunin netlíking og endurnýtt millistöð)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Stjórnflötusamræming og gatagerðarferli

`mpath-ctl` er aðeins háð `mpath-codec` og `thiserror`, er ekki tengt NAT-flokkun, gatagerðarstefnu né gagnaflötur. Allar merkja tegundir fara í gegnum samstæð boðahúfuð `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` til að einangra stýrnarými:

- `0x0000..=0x00FF`: Samningsstofnun og flervegas afleiðatillaga
- `0x0100..=0x01FF`: Gatagerðargetta skipti og tvístaka árekstravelmun
- `0x0200..=0x02FF`: Cone UDP fjölportasamvirki gatagerðarmerki
- `0x0300..=0x03FF`: Samhverf NAT portaspá og tíðnaskrun gatagerðarmerki
- `0x0400..=0x04FF`: TCP samstund opnun samstillt merki
- `0x8000..=0xFFFF`: Ýtri atvinnubundin sértæk stjórnviðbót

```mermaid
sequenceDiagram
  participant A as Númer A (mpath-hio / líking)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Númer B

  A->>Ctl: Stofna stjórngeisla (SSH stdio / millistöð / beint tengi)
  Ctl-->>B: Setja upp tvíátta ánægjulega stjórngeisla
  Note over A,B: Tryggingarvegur klár, hægt að stofna samning með RelayLink án bið

  par Fasi 1: Getta-skipti og hlutvarp (0x0100)
    A->>B: PunchProfile (NatType, framboðaður netfangur, local_nonce)
    B->>A: PunchProfile (NatType, framboðaður netfangur, remote_nonce)
  end
  Note over A,B: Þegar báðar hliðar hefja gatagerð samstundar, bresta árekstravelmuni án stöðu eftir local_nonce > remote_nonce

  alt Beint tengi skilyrði uppfyllt
    Note over A,B: Velja stefnu samkvæmt 9x9 NAT matriki (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate samvirkt tíma merki
    B-->>A: PunchStrategy::respond svara og tengja staðbundinn sokk
    A<-->B: Samhliða frumkvæmir á sama handfangi og PunchPacket staðfesting
    Note over A,B: Nýlausk fd-skifti flytur Vec<PunchedPath> yfir í mpath-core flervegas samansafn
  else Samhverf veggur lokun eða vegur úrrun afturdráttur
    Note over A,B: Hinn afturdráttur og hvíta lista vernd, haldu RelayLink tryggingarvegi
  end
```

## Ásynkron og nóttalaus hönnun

- Fullkomin eignargrunnur: `AsyncLink<B: OwnedBuf>` endurgrefin búfa eignargrunn með `send_to(dst, buf)` og `recv_from(buf)`, og með `SlabPage` og `LocalSlabPool` uppfylla stöðugleika án höskupa, virkja `UDP_SEGMENT` í skeytubúni á Linux og keyra naumalaust á Windows og macOS.
- Stjórnflötur og gagnaflötur losaðar: `ControlBootstrap` og `ControlChannel` eru aðeins ábyrgðir upphaflegri merkjabindingu og ótengdu boðadreifingu, henta SSH stdio, millistöð, sértækum flutningi eða beinni leiðslu.
- Samhverf stökkt gatagerð: `PunchStrategy<B, H>` sameinar virk enda `initiate` og hlutlausa enda `respond`, Cone, Sym (með EasyTier 84/25 sokkabólkum og fullri LCG portaspjotti) og TCP samstund opnun stefna eru allt inn í `mpath-punch`; `DualStackProfile` samstunda keppist um fjórar óháðar geislar: alnet IPv4, alnet IPv6, skynjunar/innanhúss IPv4 (Tailscale / LAN) og skynjunar IPv6, fyrsta treffa stofnar samning, aðrar geislar með `HioMpPathAdder` í netinu varma samansafni; veg MTU notar IPv4 `1340->1472 B` og IPv6/skynjun `1200->1452 B` flokkgreining rannsókn, í samstillingu við `dont_frag_ok` vernd, `EMSGSIZE` nýlausk RTT minnka hámark og blönduð straum hvítt hol rannsókn eftir þörf lægging endurrannsókn.
- Ásynkron án hindrun flervegas og straumþrengslestíðanir: Hver hindrandi geisli er ásynkrona tómt af sjálfstæðu TX verkefni, fjarlægir hæga geisla þegarhindrun; `StreamClass` úthlitar `Highspeed` (skammti skalli og tilviljunarpakkauppgeislan losuð, trTCM mælaráðnir sjálfrækt rannsókn) fyrir háþróunar og beðnastraum, `Smooth` fyrir bakgrunnssamhæfingsstraum, og með ECF/BLEST ójöfnuðum RTT tíðanir forðar alnet og lágskammta túneli blöndun sem getur vakið endurröðun hindrun; TCP undirgeislar sem lýsa `RELIABLE_STREAM` sleppa pakka stigi endursending og öðru stigi þrengslestjórnun.

## Netlíkingarval og innbyggður rammi

Samnburður á algengum Rust netlíkingarlausn er eftirfarandi:

| Lausn                    | Virkunarvél                                                            | Hlutgerð                                    | Samhæfing við `hio` og flutningsstöðumálavél                                                                                          |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Staðlaður sértimakerfi og samansettan hringa                           | UDP / QUIC prótotölustakki                  | Hugleiðing næst, en ekki upprunalega samhæft `AsyncLink<OwnedBuf>` og flervegas NAT matriki                                           |
| `turmoil`                | Skera `tokio::net` og skipta skammti og uppgeislun                     | Tokio dreifað þjónusta                      | Hófast við `tokio`, passar ekki við sans-I/O og `hio`                                                                                 |
| `madsim`                 | Skipta Tokio keyrslutíma og skera tíma og tilviljunaráfrumun           | Tokio fjöldi stöðug próf                    | Sterk við `tokio`, innleiðir mikla keyrslutíma tengingu                                                                               |
| `Linkem`                 | Linux `netns` og kjarna `netem` myndnetkort                            | Linux raunverulegur tvítta svartkassi       | Háð Linux root réttindum, ekki hægt að endurkalla á millisekúndum á macOS staðbundinn                                                 |
| [mpath-sim](./mpath-sim) | Staðlaður skrunin atburðatími, `LinkProfile` og 9 stiga myndbundin NAT | Prótotölukjarni, gatagerðavél og `hio` hnit | Nýlaus ytri keyrslutíma hást, styður 10s millisekúndun endurkalla alnet pakkauppgeislan, ISP eintakshringa mælaráðnir og NAT gatagerð |

Líkingarpakki setur `publish = false` í `Cargo.toml`, vandamál eru fyrst endurkallað og lagað í [mpath-sim](./mpath-sim) í afnetinu, síðan fleira véla alnet raunpróf.

## Modullista

Vinnusvæðið inniheldur 17 hátt tengt pakka, allir virkjaðir nýlausk `Arc` / `Mutex` / atómaleiðar og all `ihash` stöðugir gáttir:

### Grunnviðmót og prótota hlutur

- [mpath-codec](./mpath-codec): Tvítölulestu/ritunarhermi, skilgreinir `Reader`, `Writer`, `Encode` og `Decode`.
- [mpath-link](./mpath-link): Keyrslutíma ótengt tengislið netfangur og getubita líkan, skilgreinir nóttalausa ásynkron `AsyncLink<B: OwnedBuf>`.
- [mpath-ctl](./mpath-ctl): Lósuð stjórnflötubindning og merkja geisla útdráttur, skilgreinir `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` og greinir `ControlMsg`.
- [mpath-doh](./mpath-doh): `hio`-smíðjaður fjölslóð RFC 8484 DoH leysi, innbyrðað innan- og erlendu leiðsenda IP hvíta lista, mótsvið keppni og óhreininda síur.
- [mpath-nat](./mpath-nat): 9 stiga `NatType` líkan, RFC 5389 STUN lestu/ritun, `NatClassifier` og NAT-PMP (RFC 6886) / PCP (RFC 6887) án stöðu lestu/ritun.
- [mpath-pubip](./mpath-pubip): Tvöfaldur staki alnet IPv4 / IPv6 rannsókn, skynjunar (Tailscale/WireGuard) netfangur geislaslitningur, BT IPv6 Mainline DHT (BEP 32 / BEP 42) og háskóla spegla köldur ræs, krós-platförun afnet atburðavörðun og krós kjarna SPSC búfill.
- [mpath-obfs](./mpath-obfs): Styður hrað `ihash` hvörf höfuð (20 bæti) og einu göngu hugbúnað `AES-128/256-GCM` / `AEGIS-128L` AEAD (32 bæti), í samskipan við `O(1)` samningsafgreiningu og `2048` bita hliðrunarvínna endurspila vernd.

### Þrengslestjórnun, kjarni, gatagerð og keyrslutími hlutur

- [mpath-cc](./mpath-cc): Fleirstefna stöðug eintal þrengslestjórnunaregnið (`Congestion` hækka sameiginlegan `CoreState`, umfatar `Highspeed`, `Smooth`, `Balanced`, `Fixed` stefnur og varma skipti).
- [mpath-core](./mpath-core): Hreint sans-I/O flervegas ARQ stöðumálavél, veitir sjálfstæðum pakkanúmer rými, `FlightRing` fasta lengd hringur á vegi rannsókn, hliðrandi bitamynstur `RecvBitmap`, krós veg 64-bit `SNACK`, `ACK_FREQUENCY` lægging, `SkipSeq` afsögn, `RELIABLE_STREAM` umferðarleið, lítil yfirtölu afturpakka afrita og `on_datagram_bytes` nóttalaus þögu vegur.
- [mpath-punch](./mpath-punch): Tvöfaldur staki samhliða gatagerð samræming og fleirstefna framkvæmd, innbyrðað `DualStackProfile`, `PunchCoordinator` og Cone UDP (`0x0200`), samhverf NAT spá tíðnaskrun (`0x0300`), TCP samstund opnun (`0x0400`) stefnur.
- [mpath-hio](./mpath-hio): `hio`-smíðjaður einn kjarni nóttalaust ásynkront keyrslutíma og flutningsmiðlar, veitir `SlabPage`, `LocalSlabPool`, skeytubúnað sendi/þögu og `UDP_SEGMENT` / `ECN_ECT0` útpakka, 4 stega bitamynstur `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` stöðug varma bætta geislar og dauðar geislar slóð endurnýting og `MpShardHandle`.
- [mpath-boot](./mpath-boot): Endurnýjanlegur tvöfaldur staki 4-geisla gatagerð, UDP keppni, TCP samstund opnun, varma samansafn og ferðast leiðsluhlutur, fyrir `msync` og `bbb` o.fl. ýtri verkfæri beint tengsl.
- [mpath-ssh](./mpath-ssh): `hio`-upprunalegur ásynkron SSHv2 stjórnflötugeisli, þarf ekki að fæða ytri `ssh` ferli til að flytja `ControlMsg` gegnum staðlaða strauma.

### Forrit enda, samhæfingaregnið og líkingarpakki

- [bbb-term](./bbb-term): Keyrslutíma óháður endi stöðumálavél (VT hermi, Screen rásarmun útreikningur, ANSI aukaleið skjáhermi og staðbundin spá sýningaregnið).
- [bbb](./bbb): Krós-platförun flervegas veikanet samskipti endi og einra lína skipa keyrsluværi, í samskipan við `mpath-boot` allra geisla gatagerð, `bbb-term` spá sýning og naumalaust sjálf virkt endur tengi.
- [msync](./msync): FastCDC stytti, sviðsútdráttur samanburður, nýlausk RTT aukaleið beinskauti, `Rc<[ChunkMeta]>` og hver kjarni SPSC `ComputePool`, sjálfstillandi `zstd` gegnskipti, SSH stjórnleiðsla, kerfi tilviljunar fastur fjölportur búfill og lausað UDP/TCP samhliða flervegas hrað aukastíga samhæfingaregnið.
- [mpath-sim](./mpath-sim): Staðlaður skrunin atburða netlíking, ISP eintakshringa mælaráðnir, `ChannelData` endurnýtt millistöð `RelayLink`, 9 stiga myndbundin NAT og endur-endur gallainnskotun og NAT gatagerð prófpakki (`publish = false`).
