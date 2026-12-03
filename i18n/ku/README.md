# Arqîmektura Veguhestina Pir-Rê û Pir-Naverber

`mpath` dîwanda protokolê veguhestina pir-rê ya serbixwe ye ji bo nûjokên nav-platfermî yên bi mezinbûna bilind, winda-bûna pakeyan û qûrşiya hesabkirinê; bi bikaranîna `hio` ji bo ajêra asînkron a yekgirtî ya tam-bûn/amber-bûn û tora pêngehên bê-vekirinê, hevkariya rûbera rêveberê, şikandina NAT, şandin û wergirtina pir-naverber û rêvebirina pakebûnê li gor herîmê ji bo komeke crate-ên veqetbar vediguhêze.

## Sînorên Modûlan û Topolojîya Gavkarî

```mermaid
flowchart TD
  App["Bikaranîna jorîn an tora vîrtûel"] --> Boot["mpath-boot (şikandina 4 kanalan a dîwazanê, STUN, vekirina TCP ya heman-demê û veqetandina rêveberê)"]
  Msync["msync (motorê heman-demkirina zêdekirî ya pir-rê û lîsteya emran)"] --> Boot
  Bbb["bbb (termînalê tora qûrş a pir-rê ya nav-platfermî, pêbîniya herêmî û ve-guheztina bê-hisûr)"] --> Boot
  Bbb --> BbbTerm["bbb-term (parçekirina VT ya makîneya rewşa paqij, heman-demkirina ferqê û pêbîniya herêmî)"]
  Boot --> Hio["mpath-hio (carûbarê bê-vekirinê yê hio, naverberên UDP/TCP û qata bicihkirinê)"]
  Boot --> Obfs["mpath-obfs (têrbûna herîmê li ser bingeha ihash û veqetandina sesyonê ya O(1))"]
  Boot --> Punch["mpath-punch (stratejîya şikandina dîwazanê, DualStackProfile û hevkarker)"]
  Boot --> PubIp["mpath-pubip (dîtina tora giştî ya dîwazanê, BT IPv6 DHT û guhdarkirina torê)"]
  Boot --> Ssh["mpath-ssh (kanala rêveberê SSHv2 ya xwe-bingehîn a hio)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (parçekirina DoH ya pir-sorçê û parastina ji zehirandina pakerdanê)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (makîneya rewşa pir-rê ya bê-I/O)"]
  Hio --> Ctl["mpath-ctl (rêvebera kontrolê û nîşaneya yekgirtî)"]
  Hio --> Punch
  Hio --> Link["mpath-link (navnîşana girêkê û AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion û hejmartina statîk a pir-stratejî)"]

  Sim["mpath-sim (nîqaşa torê ya derûnavî ya publish=false û veguheztina veqetandî)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Hevkariya Qata Rêveberê û Prosesê Şikandina NAT

`mpath-ctl` tenê girêdayî `mpath-codec` û `thiserror` ye, bi dabeşkirina NAT, stratejîya şikandinê an rûbera daneyan re girêdayî nîne. Hemû nîşane li gor pûtika peyamê ya yekgirtî `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` qadê rêvekirinê veqetin:

- `0x0000..=0x00FF`: destpêkirina sesyonê û hevkariya metadata-ya pir-rê
- `0x0100..=0x01FF`: guheztina profîla qabiliyeta şikandinê û hevkariya dûrêketina ji lêdana her du alî
- `0x0200..=0x02FF`: nîşane ya şikandina hevkariyê ya Cone UDP ya pir-portan
- `0x0300..=0x03FF`: nîşane ya pêbîniya portan û şikandina frekansa skane-kirî ya NAT a simetrîk
- `0x0400..=0x04FF`: nîşane ya hevkariya vekirina heman-demê ya TCP
- `0x8000..=0xFFFF`: firekirina rêvebera xwe-destnîşankirî ya karûbarê jorîn

```mermaid
sequenceDiagram
  participant A as Nûjoka A (mpath-hio / nîqaş)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Nûjoka B

  A->>Ctl: ava-kirina kanala rêveberê (SSH stdio / veguheztin / girêdana rasterast)
  Ctl-->>B: ava-kirina kanala rêvebera beralî-berûyê ya bawer
  Note over A,B: rêya ewlehkirî amade ye, dikare bi RelayLink bê çav-avakirina sesyonê

  par Pêvekirina Yekem: Guheztina Profîlê û Dayînê Rola (0x0100)
    A->>B: PunchProfile (NatType, navnîşanên hevkar, local_nonce)
    B->>A: PunchProfile (NatType, navnîşanên hevkar, remote_nonce)
  end
  Note over A,B: dema her du alî heman demê şikandinê dest pê dikin, li gor local_nonce > remote_nonce bê-rewşê ji lêdana leşkerî derdikeve

  alt heke şertên girêdana rasterast pêk were
    Note over A,B: li gor matrixê NAT 9x9 stratejî tê hilbijartin (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: nîşaneya dem-kirî ya hevkariyê ya PunchStrategy::initiate
    B-->>A: bersiva PunchStrategy::respond û girandina soketa herêmî
    A<-->B: dîtina paralel li ser heman destê û piştrastkirina PunchPacket
    Note over A,B: veguheztina bê-fd ya Vec<PunchedPath> bo komkirina pir-rê ya mpath-core
  else heke dîwara simetrîk qut be an rê demê dînişê veqetîne
    Note over A,B: di nav veguheztina demê û parêza lîsteya reş de, rêya RelayLink wek rêya qut-kirinê tê parastin
  end
```

## Sazkirina Asînkron û Bê-Vekirinê

- Veguhestina xwedîkarî ya tam-bûnê: `AsyncLink<B: OwnedBuf>` bi `send_to(dst, buf)` û `recv_from(buf)` xwedîkarîya pêngehê ve dexe rêya xwe, bi `SlabPage` û `LocalSlabPool` ve belavkirina sifir-heapê ya sabît dibe; li Linux `UDP_SEGMENT` otomatîk dest pê dike, li Windows û macOS bê-alîkarî dimeşe.
- Veqetandina rûbera rêveberê ji rûbera daneyan: `ControlBootstrap` û `ControlChannel` tenê berpirsiyariya hevkariya nîşane-destpêkê û belavkirina peyaman a bê-girêdayî digirin; guncawbiya SSH stdio, veguheztin, veguhestina xwe-destnîşankirî an destpêka girêdana rasterast.
- Şikandina simetrîk a veqetbar: `PunchStrategy<B, H>` yekgirtî dorpêça aliyê çalak `initiate` û aliyê pasîf `respond` kediye; stratejîyên Cone, Sym (ku çepheya socket-ên EasyTier 84/25 û lêdana portan ya LCG ya dema temam dihewîne) û vekirina heman-demê ya TCP hemû di `mpath-punch` de hatine têkbarkirin; `DualStackProfile` li heman demê 4 kanalên serbixwe yên tora giştî IPv4, tora giştî IPv6, tora veqetandî/herêmî IPv4 (Tailscale / LAN) û tora veqetandî IPv6 diqeleşîne; yeka yekem ku bi rê ve dike sesyonê ava dike, kanalên din bi `HioMpPathAdder` ve hevgirtina garm a li ser torê; MTU-ya rê li gor malbata IPv4 `1340->1472 B` û IPv6/veqetandî `1200->1452 B` dîtina cuda-digire, bi parastina `dont_frag_ok`, veqetandina sînorê jorîn ya `EMSGSIZE` bê-RTT û dîtina reş-çalavê herîma tevlihev li gor hewceyê daskêşandina rê dîsa dîtina.
- Pir-rê ya asînkron a bê-asteng û rêzkirina pakebûnê li gor herîmê: her rêya astengkirî ji hêla karekî TX ya serbixwe ve asînkron vala dike, astenga ser-kuçika rêya hêdî dûr dixe; `StreamClass` ji bo herîmên xweşbûna bilind û xweste-bê `Highspeed` (veqetandina mezinbûna pêngavî û winda-bûna pakeyan ya rasthatinî, kirşandina çalakbûna sînorê lezê ya trTCM û dîtina dîsa), ji bo herîmên heman-demkirina paşxanê `Smooth` dide, û bi rêzkirina RTT-ya cuda ya ECF/BLEST ji tevlihevkirina tora giştî û tunelê mezinbûna kêm dûr dikeve ku astenga ji nû-çephekirinê çêke; rêyên bin-TCP yên ku `RELIABLE_STREAM` dihêlin ji nû-şandina asta pakeyê û rêvebirina pakebûnê ya duyemîn derbas dibin.

## Hilbijartina Nîqaşa Torê û Çarçoveya Di Nav de

Berhevdana çareseriyên nîqaşa torê yên gelemperî di Rust de wiha ye:

| Çareserî                 | Mekanîzama Xebatê                                                         | Qata Guncav                                             | Guncawbûna bi `hio` û makîneya rewşa veguhestinê                                                                                                         |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Demjimêra vîrtûel a diyarker û rêzên veqetbar                             | Dîwanda protokolê UDP / QUIC                            | Rêya bêtirî nêzîk e, lê bi xwe-bûnê ne guncavbiya `AsyncLink<OwnedBuf>` û matrixê pir-rê NAT                                                             |
| `turmoil`                | Dûvavakirina `tokio::net` û çêkirina mezinbûn û winda-bûna pakeyan        | Xizmeta belavbûyî ya Tokio                              | Girêdayî `tokio`, ne guncav ji bo bê-I/O û `hio`                                                                                                         |
| `madsim`                 | Cihguhastina carûbarê Tokio û xwarana demjimêrê û sorça rasthatinî        | Testa diyarker a komûna Tokio                           | Girêdana qels a `tokio`, veberhênanê carûbarê giran                                                                                                      |
| `Linkem`                 | `netns` ya Linux û karta torê vîrtûel a `netem` ya navokê                 | Testa zêdekirî ya sînwera reş ya bînarê rastîn li Linux | Girêdayî destûrên root ê Linux, ne gengaz li macOS-ê li astê ms-ê were dîsa çêkirin                                                                      |
| [mpath-sim](./mpath-sim) | Demjimêra derûnavî ya diyarker, `LinkProfile` û NAT-ya vîrtûel a 9 rewşan | Navokê protokolê, şikander û ajêra `hio`                | Sifir girêdayî carûbarê derve, piştgiriya dîsa çêkirina winda-bûna pakeyên WAN, sînorê lezê ya kûpa tokenê ya ISP û şikandina NAT di 10s de li astê ms-ê |

Pakê nîqaşê di `Cargo.toml` de `publish = false` diyar dike; pirsgirêk pêşî li [mpath-sim](./mpath-sim) de wek offline dîsa çêkirin û rastkirin, piştre pîvandina rastî ya pir-nûjoke li tora giştî.

## Lîsteya Modûlan

Qada karkerê 17 pakeyên bilez-hev dihewîne; bi temamî sifir `Arc` / `Mutex` / guherbarên atomî û deriyê statîk ê `ihash`-ê bi temamî çalak dikin:

### Rûberên Bingehîn û Qata Protokolê

- [mpath-codec](./mpath-codec): koderê binarê, pênaseya `Reader`, `Writer`, `Encode` û `Decode`.
- [mpath-link](./mpath-link): modela navnîşana girêkê û bitên qabiliyetê ya bê-girêdana carûbarê, pênaseya `AsyncLink<B: OwnedBuf>` ya asînkron a bê-vekirinê.
- [mpath-ctl](./mpath-ctl): veqetandina rûbera rêveberê ya hevkariyê û kanala nîşane-çalak, pênaseya `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` û `ControlMsg` ya her-qadî.
- [mpath-doh](./mpath-doh): parçekerê DoH a RFC 8484 ya pir-sorçê li ser bingeha `hio`, bi lîsteya spî ya IP-ên destpêka navxweyî û derve, pêşbazîya li hember hev û parastina ji zehirandina pakerdanê.
- [mpath-nat](./mpath-nat): modela 9 rewşan a `NatType`, koder/des-koderê STUN ya RFC 5389, `NatClassifier` û koder/des-koderê bê-rewşê yê NAT-PMP (RFC 6886) / PCP (RFC 6887).
- [mpath-pubip](./mpath-pubip): dîtina tora giştî IPv4 / IPv6 ya dîwazanê, derxistina qadan a cuda ya navnîşanan ji tora veqetandî (Tailscale/WireGuard), destpêka sar a DHT-ya Mainline ya BT IPv6 (BEP 32 / BEP 42) û nûçeyên mirgoriyê yên nav-platfermî û bîrgeha SPSC ya nav-darîn.
- [mpath-obfs](./mpath-obfs): piştgiriya sereka têrbûna `ihash` a lezgîn (20 bayt) û AEAD-ya hardware ya yek-lêdanê `AES-128/256-GCM` / `AEGIS-128L` (32 bayt), bi veqetandina sesyonê ya `O(1)` û pencewaha valê ya `2048` bitan ji bo parastina ji nû-şandinê.

### Qata Rêvebirina Pakebûnê, Navok, Şikandin û Carûbarê

- [mpath-cc](./mpath-cc): motorê rêvebirina pakebûnê ya hejmartina statîk a pir-stratejî (`Congestion` `CoreState` ya hevpar berhevdare; stratejîyên `Highspeed`, `Smooth`, `Balanced`, `Fixed` û guheztina garm dihewîne).
- [mpath-core](./mpath-core): makîneya rewşa ARQ ya pir-rê ya paqij bê-I/O; qada hejmara pakeyê ya serbixwe, `FlightRing` şopandina dirêjî-festeyî ya rêze-yekî ya li ser rê, pencewaha `RecvBitmap` ya gerok, `SNACK` 64-bit nav-rêyî, daskêşana frekansa `ACK_FREQUENCY`, emeliya `SkipSeq`, rêya paşperest a `RELIABLE_STREAM`, klonkirina pakeya qeraxê ya zêdebûna qels û rêya wergirtina bê-vekirinê ya `on_datagram_bytes` dihewîne.
- [mpath-punch](./mpath-punch): hevkariya şikandina dîwazanê ya paralel û pêkanîna pir-stratejî; bi `DualStackProfile`, `PunchCoordinator` û stratejîyên Cone UDP (`0x0200`), pêbîniya skane-kirî ya NAT a simetrîk (`0x0300`) û vekirina heman-demê ya TCP (`0x0400`) dihewîne.
- [mpath-hio](./mpath-hio): carûbarê asînkron a bê-vekirinê ya yek-darîn û naverbera veguhestinê li ser bingeha `hio`; `SlabPage`, `LocalSlabPool`, şandin/wergirtina komî û valakirina `UDP_SEGMENT` / `ECN_ECT0`, `MuxTimerWheel` pencewaha 4-pêngav, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` zêdkirina garm a rêyên dînamîk û vegerandina cihên rêyên mirî û `MpShardHandle` dide.
- [mpath-boot](./mpath-boot): qata destpêka dîwazanê ya 4 kanalan a veqetbar, pêşbazîya UDP, vekirina heman-demê ya TCP, komkirina garm û rêvebera gerbûnê; ji bo alavên jorîn wek `msync` û `bbb` ye ku rasterast girêdayî ne.
- [mpath-ssh](./mpath-ssh): kanala rûbera rêveberê ya SSHv2 asînkron a bi `hio`-xwebûnî; bê ku pêdivî bi çêkirina prosesê `ssh` ya derve hebe, `ControlMsg` bi rêya herikê standard veguhazine.

### Termînalên Karûbarê, Motorê Heman-demkirinê û Pakên Nîqaşê

- [bbb-term](./bbb-term): makîneya rewşa termînalê ya bê-girêdana carûbarê (parçekerê VT, hesabkirina ferqê ya tora Screen, çêkirina ANSI ya zêdekirî û motorê vegerandina xwedbîna herêmî).
- [bbb](./bbb): termînalê koka qûrşa torê ya pir-rê ya nav-platfermî û alava çêkirina emranek-ser-hevre; bi şikandina hemû kanalan a `mpath-boot`, vegerandina xwedbîna `bbb-term` û ve-guheztina otomatîk a bê-alîkarî.
- [msync](./msync): motorê heman-demkirina zêdekirî ya lez a pir-rê, li ser bingeha parçeya FastCDC, berhevdana kurtîna qadan, xwestina zêdekirî ya rasterast bê-RTT, `Rc<[ChunkMeta]>` û `ComputePool` ya SPSC ya her-darînê, veguhertina xwe-şikandî ya `zstd`-paşperest, destpêka rêveberiya SSH, tora portên pir-ji-xwebûyî yên destnîşankirî yên pergalê û paralela UDP/TCP-ya veqetandî.
- [mpath-sim](./mpath-sim): pakê testê nîqaşa torê ya derûnavî ya diyarker, sînorê lezê ya kûpa tokenê ya ISP, veguheztina `RelayLink` a `ChannelData`, NAT-ya vîrtûel a 9 rewşan û têkbarkirina kêmasiya derî-derî û testê şikandina NAT (`publish = false`).
