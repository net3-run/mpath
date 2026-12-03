# Struchtúr Ghluaise Ilbhéalaigh Iliompróra

Is é `mpath` sraith-phrótacail neamhspleách gluaise ilbhéalaigh do nódanna trasplatfoime le délagh ard, leá ard pacéití agus cumas ríomhaireachta lag, a dhéanann úsáid as tiomán asionrach aonair iompraíocht/comhláide `hio` agus paileál buafairí as-cóip, ag cur scaradh idir ceangal ardfhéin, garránach stáitse NAT, cur/faq ar iompróra iliompra agus rialú cionnaithe ar bhonn sruth ina gcluain chrate atá in-steachaithe mar theaghlach.

## Smeanna na n-eanach agus toipeolaíocht dleathach

```mermaid
flowchart TD
  App["Aplacáid uachtair nó líonra fíochta"] --> Boot["mpath-boot (garránach 4-srátha dhá-staca, STUN, osclaíocht chomhcheannaigh TCP agus treorú athúsáide)"]
  Msync["msync (inneall shioncrónaithe abhlainne ilbhéalaigh agus líne ordaithe)"] --> Boot
  Bbb["bbb (deiridh líonra laige ilbhéalaigh trasplatfoime, réamhthuartha áitiúil agus athcheangal gan mheas)"] --> Boot
  Bbb --> BbbTerm["bbb-term (anailísiú VT meaisín staid ghlan, sioncrónú difreochta agus réamhthuartha áitiúil)"]
  Boot --> Hio["mpath-hio (rith-ama as-cóip hio, iompróirí UDP/TCP agus sraith chomhdhéantach)"]
  Boot --> Obfs["mpath-obfs (meascadh srutha bunaithe ar ihash agus dísheolacht seisiúin O(1))"]
  Boot --> Punch["mpath-punch (straitéiseanna garránaigh dhá-staca, DualStackProfile agus comhordaitheoir)"]
  Boot --> PubIp["mpath-pubip (scagáil phoiblik dhá-staca, DHT IPv6 BT agus éisteacht líonra)"]
  Boot --> Ssh["mpath-ssh (sraith rialaithe SSHv2 dúchacha hio)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (anailísiú DoH ilfhoinse agus scagadh in-gháinne)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (meaisín staid ilbhéalaigh gan I/O)"]
  Hio --> Ctl["mpath-ctl (treorú rialaithe agus comharthaíocht aonach)"]
  Hio --> Punch
  Hio --> Link["mpath-link (seoltaí ceangail agus AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion agus eangaireach stadaiceach il-ghnásh)"]

  Sim["mpath-sim (simiúchán líonra scoilte publish=false agus athúsáid meánach)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Comhordanú ar an sraith rialaithe agus sreabhadh garránaigh

Ní bhraitheann `mpath-ctl` ach ar `mpath-codec` agus `thiserror`, agus ní dhéanann sé ceangal le ginearaltaíocht NAT, straitéis gharránaigh nó ardfhean na sonraí. Rotalaítear gach cineál comharthaíochta trí scannáil aonach na híompair `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` ag scaradh spás rathail:

- `0x0000..=0x00FF`：Tosú seisiúin agus coinbhriú meiteashonraí ilbhéalaigh
- `0x0100..=0x01FF`：Malartas curiarscáide cumachta garránaigh agus comhordanú cosúis bhrú idir an dá dheasc
- `0x0200..=0x02FF`：Comharthaíocht garránaigh comhpháirteacha ilphórta Cone UDP
- `0x0300..=0x03FF`：Comharthaíocht réamhthuartha phórta NAT shiméadrach agus garránach scanáil tréimhse
- `0x0400..=0x04FF`：Comharthaíocht chomhordanaithe osclaíochta chomhcheannaigh TCP
- `0x8000..=0xFFFF`：Leathnú rialaithe saincheaptha gnó uachtair

```mermaid
sequenceDiagram
  participant A as Nód A (mpath-hio / simiúchán)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Nód B

  A->>Ctl: Aonraith sraith rialaithe (SSH stdio / meánach / díreach)
  Ctl-->>B: Aonraith sraith rialaithe chinearálta dhéthreo
  Note over A,B: Ceadbhealach réidh, is féidir seisiún a bhunú trí RelayLink gan fanacht

  par Céim 1: Malartas curiarscáide agus toghadh ról (0x0100)
    A->>B: PunchProfile (NatType, seoltaí roghaithe, local_nonce)
    B->>A: PunchProfile (NatType, seoltaí roghaithe, remote_nonce)
  end
  Note over A,B: Nuair a thosaíonn an dá thaisteal garránach ag an am céanna, briseann local_nonce > remote_nonce an imní gan staid

  alt Coinníollacha ceangail dhíreach sásaithe
    Note over A,B: Roghnú straitéise de réir matrúis NAT 9x9 (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: Comharthaíocht chomhordanaithe PunchStrategy::initiate
    B-->>A: Freagra PunchStrategy::respond agus ceangal an ascaigh áitiúil
    A<-->B: Deimhneamh comhchéannach céanna agus deimhniú PunchPacket
    Note over A,B: Aistear Vec<PunchedPath> chuig meascán ilbhéalach mpath-core gan athrú fd
  else Gáil shiméadrach nó cúlaitheime ceangail
    Note over A,B: Imligh cúlaithe agus cosaint liosta dhub, coinnigh RelayLink mar shraith cúltaca
  end
```

## Deighilt asionrach agus dearadh as-cóip

- Iompar eangltasach iomaitheach: fhilltear eangltas an bhufa ar `AsyncLink<B: OwnedBuf>` tríd `send_to(dst, buf)` agus `recv_from(buf)` ar an nglacadh céanna, le `SlabPage` agus `LocalSlabPool` chun neamh-chomhordú díleabhsáin sa chumraim a bhaint amach, cheadaítear `UDP_SEGMENT` mionmhaistreach go huathoibríoch ar Linux, agus oibríonn sé go réamhaireach ar Windows agus macOS.
- Scaradh ardfhéin agus ardfhean na sonraí: `ControlBootstrap` agus `ControlChannel` a chinníonn ceangal comharthaíochta tosaigh agus dháileadh scannán gan ceangal, agus a oibríonn leis SSH stdio, meánach, iompar saincheaptha nó treorú ceangail dhíreach.
- Garránach in-steachaithe siméadrach: `PunchStrategy<B, H>` a chomhcheanglaíonn `initiate` an tsrátha gníomhaigh agus `respond` an tsrátha éisiaigh, ag ghlacadh straitéise Cone, Sym (le sraith 84/25 ascaigh EasyTier agus spréachadán phórta LCG ar feadh na tréimhse iomláine) agus osclaíocht chomhcheannaigh TCP i `mpath-punch`; déanann `DualStackProfile` comh-thartú ar na ceithre shraith neamhspleácha IPv4 phoiblik, IPv6 poiblik, IPv4 déanamhar/líonra inmhuineach (Tailscale / LAN) agus IPv6 déanamhara, a bhunaíonn an seisiún ar an gcéad bhuail, agus a chuireann na sráith eile i meascán teasa ar líne tríd `HioMpPathAdder`; úsáidtear MTU srátha le scoilte deirneacha IPv4 `1340->1472 B` agus IPv6/déanamhar `1200->1452 B`, i gcomhpháirt le cosaint `dont_frag_ok`, srianú uachtair neamh-RTT `EMSGSIZE` agus anailísiú gaothíosa ar shruthanna meascaithe chun torthaí a mhodhnú de réir an riachtanais.
- Ilbhealach asionrach gan blocáil agus seolad cionnaithe ar an sruth: dréanann gach sráth bhlocálach go háitiúil le tasc TX neamhspleách, ag scrioigh imní ceann na cúile ar an sráth mall; dáilíonn `StreamClass` `Highspeed` (comhréir délagh agus caillteanas pacéití randamach in-gháinne, leasú tráthúil trTCM) do shruthanna ardcumais agus pointean sruthaithe, `Smooth` do shruthanna sioncrónaithe cúil, agus déanann sé comhordanú RTT éagsúil ECF/BLEST chun imní ath-shreabhadh a sheachaint nuair a rithonnidh sruthanna poiblik agus túnel délagh íseal le chéile; léiríonn `RELIABLE_STREAM` ar fhsráthanna TCP a n-imeoidh athsheoladh pacéit agus cionnaithe daraigh.

## Roghnú simiúcháin líonra agus críochra inbhéartaithe

Téann comparáid idir ábhair simiúcháin líonra coitianta i Rust mar a leanas:

| Ábhar                    | Meicnic oibre                                                                | Cead oibre                                            | Comhordanú le `hio` agus meaisín staid na gluaise                                                                                                                 |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Clóg fhíochta dheimhneach agus cuaillí comhdhéanta                           | UDP / QUIC sraith-phrótacail                          | An coincheap is gaire, ach ní oibríonn sé go dúchacha le `AsyncLink<OwnedBuf>` ná le matrúis NAT ilbhéalaigh                                                      |
| `turmoil`                | Giorraíonn `tokio::net` chun délagh agus caillteanas a insint                | Seirbhísí dáileacha Tokio                             | Ceangailte le `tokio`, ní oiriúnach do ghlan-I/O ná do `hio`                                                                                                      |
| `madsim`                 | Athraíonn rith-ama Tokio agus gafaíonn an chlog agus an foinse randamach     | Tástálacha dheimhneacha comhpháirteacha Tokio         | Ceangal láidir le `tokio`, ceangal trom rith-ama a thabhairt isteach                                                                                              |
| `Linkem`                 | `netns` Linux agus cártánach fíochta `netem` an kairn                        | Tástáil dhorcha binéid dhíreacha Linux                | Braitheann ar chumhacht root Linux, ní féidir athláithriú millrónach áitiúil ar macOS                                                                             |
| [mpath-sim](./mpath-sim) | Clóg fhíochta dheimhneach díscoirthe, `LinkProfile` agus NAT fíochta 9-stata | Croíphrótacal, inneall garránaigh agus tiomáint `hio` | Níl ach ceangal seachtrach rith-ama, tacaíonn sé le hathláithriú millrónach caillteanais idirlín, srianadh cluaise tóicéin ISP agus garránach NAT laistigh de 10s |

Socraíonn an pacáiste simiúcháin `publish = false` i `Cargo.toml`, ábhair a athláithriú agus a shocrú go dtosaigh offline i [mpath-sim](./mpath-sim), agus ansin tástáil dhíreach ar an idirlín iolracha a dhéanamh.

## Liosta modúlacha

Áirítear 17 phacáiste ard-chomhcheangailte sa réigiún oibre, le nialas ar `Arc` / `Mutex` / athróga aindigh agus gáth chun `ihash` stadaiceach a choinneáil:

### Idirlíonta bonnacha agus sraith phrótacail

- [mpath-codec](./mpath-codec)：Codaire/éad-chodaire binéid, a shainíonn `Reader`, `Writer`, `Encode` agus `Decode`.
- [mpath-link](./mpath-link)：Samhail seoltaí ceangail agus bít cumhachta gan ceangal rith-ama, a shainíonn `AsyncLink<B: OwnedBuf>` asionrach as-cóip.
- [mpath-ctl](./mpath-ctl)：Comhshaol ceangail ardfhéin agus comharthaíochta as-chéile, a shainíonn `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` agus `ControlMsg` rannaithe.
- [mpath-doh](./mpath-doh)：Anailíseoir DoH RFC 8484 ilfhoinse bunaithe ar `hio`, le liosta bán IP treoraithe tíre agus thar lear, comórtas tástailte agus scagadh in-gháinne áitiúil.
- [mpath-nat](./mpath-nat)：Samhail `NatType` 9-stata, códú/éad-chódú STUN RFC 5389, `NatClassifier` agus códú/éad-chódú gan staid do NAT-PMP (RFC 6886) / PCP (RFC 6887).
- [mpath-pubip](./mpath-pubip)：Scagáil IPv4 / IPv6 poiblik dhá-staca, earráid seoltaí déanamhara (Tailscale/WireGuard), DHT Mainline IPv6 BT (BEP 32 / BEP 42) agus tosú fuar scátháin ollscoil, éisteacht ar fhreagracht gearrtha trasplatfoime agus páipéar SPSC tras-chroi.
- [mpath-obfs](./mpath-obfs)：Tacaíonn le ceann meascachta `ihash` fad-éadach (20 bhiYTE) agus AEAD caighdeánach hardwairéireach `AES-128/256-GCM` / `AEGIS-128L` (32 bhiYTE), le `O(1)` dísheolacht seisiúin agus gluaisfhuinneog `2048` bhiYTE in-athúsáid.

### Cionnaithe, croí, garránach agus sraith rith-ama

- [mpath-cc](./mpath-cc)：Inneall rialaithe cionnaithe le héangaireach stadaiceach il-ghnásh (`Congestion` a ardaitheann `CoreState` roinnte, ag áireamh `Highspeed`, `Smooth`, `Balanced`, `Fixed` agus malartú teasa).
- [mpath-core](./mpath-core)：Meaisín staid ARQ ilbhéalaigh gan I/O glan, a sholáthraíonn spás uimhreacha pacéite neamhspleácha, rianáil ar an mbealach `FlightRing` fréamhach fhaid choinnithe, `RecvBitmap` gluaisbhiteama, `SNACK` 64-bhiYTE tras-sráith, `ACK_FREQUENCY` ísliú minicíochta, `SkipSeq` saoradh, `RELIABLE_STREAM` timpeallbhealach, clónaíocht micreachreath pacáiste deireanaigh agus `on_datagram_bytes` glacadh as-cóip.
- [mpath-punch](./mpath-punch)：Comhordanú garránaigh comhcheannach dhá-staca agus cur i bhfeidhm il-ghnásh, le `DualStackProfile`, `PunchCoordinator` agus straitéise Cone UDP (`0x0200`), réamhthuartha NAT shiméadrach scanáil tréimhse (`0x0300`), osclaíocht chomhcheannaigh TCP (`0x0400`).
- [mpath-hio](./mpath-hio)：Rith-ama asionrach as-cóip aon-choir agus iompróir gluais bunaithe ar `hio`, a sholáthraíonn `SlabPage`, `LocalSlabPool`, cur/faq mhaistreach agus eascairí `UDP_SEGMENT` / `ECN_ECT0`, `MuxTimerWheel` 4-ghlós bhiteama, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` sráith dinimiciúla teasa agus aistrigh sráithe marbha le `MpShardHandle`.
- [mpath-boot](./mpath-boot)：Sraith treoraithe in-athúsáid do gharánach 4-srátha dhá-staca, comórtas UDP, osclaíocht chomhcheannaigh TCP, comhchruinniú teasa agus ramhal, do ghlacadh díreach ag uirlisí uachta `msync` agus `bbb`.
- [mpath-ssh](./mpath-ssh)：Sraith rialaithe SSHv2 asionrach bunaithe ar `hio` a dhéanann an chur i bhfeidhm dúchach, gan próiseas `ssh` seachtrach a bhaint amach chun `ControlMsg` a iompar trí shruth caighdeánach.

### Deiridhí, innall sioncrónaithe agus pacáiste simiúcháin

- [bbb-term](./bbb-term)：Meaisín staid deiridh gan dleacht rith-ama (anailíseoir VT, ríomh difreochta greille Screen, rindreáil abhlainne ANSI agus innall eangaithe áitiúil).
- [bbb](./bbb)：Deiridh eagarthach ilbhéalaigh trasplatfoime do líonraí laige agus uirlis rith ordairt aonair, a chomhcheanglaíonn garránach iomlán `mpath-boot`, réamhthuartha eangaithe `bbb-term` agus athcheangal uathoibríoch gan imeascacht.
- [msync](./msync)：Inneall sioncrónaithe abhlainne ilbhéalaigh ardluas bunaithe ar mhionchodú FastCDC, comparáid chomhréagar réigiún, treorú abhlainne RTT nialasach, `Rc<[ChunkMeta]>` agus `ComputePool` SPSC in aghaidh an chroi, tréshreapadh `zstd` othúlach, treorú rialaithe SSH, paileál ilphórta randamach caighdeánach an chórais oibriúcháin agus comhcheannas UDP/TCP scartha.
- [mpath-sim](./mpath-sim)：Pacáiste tástála simiúcháin líonra dheimhneach díscoirthe, srianadh cluaise tóicéin ISP, athúsáid meánach `ChannelData` `RelayLink`, NAT fíochta 9-stata agus insinte fáillíochta ón deireadh go deireadh agus tástáil garránaigh NAT (`publish = false`).
