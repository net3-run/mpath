# Càradh Gluasad Slighe-Iomraidh Meadhan-Iomraidh

Tha `mpath` na stac phrotacail gluasaid slighe-iomraidh neo-eisimeileach airson nodan eadar-phlatafoirm le dà-mhoile àrd, call-phasaidh àrd is cumhachd àireamhach lag, a' gabhail draibhear neo-sho-rudhailteach aonair crìochnaichte/deiseil le `hio` is clàrsa boghaid gun chòd, a' sgaradh cruthachadh ceangail aghaidh-smachd, crith-geug NAT, seirbheis is glacadh meadhan-iomraidh is smachd chragaidh a rèir sruth gu teaghlach crate plug-in.

## Crìochan Modulan is Earrantas Earbsachd

```mermaid
flowchart TD
  App["Applacaid no lìonra brìgheil aig a' mhullach"] --> Boot["mpath-boot (crith-geug dà-stac 4-ràithe, STUN, fosgladh aig an aon àm is ath-chleachdadh TCP mar stiùir)"]
  Msync["msync (innsean co-ghnàthaich meudachaidh slighe-iomraidh is loidhne-àithne)"] --> Boot
  Bbb["bbb (teirminal eadar-phlatafoirm slighe-iomraidh lìonra-lag, ro-mhaiseadh ionadail is ath-cheangal gun bheachd)"] --> Boot
  Bbb --> BbbTerm["bbb-term (màinia staid glan, parsachd VT, co-ghnàthaich diofa is ro-mhaiseadh ionadail)"]
  Boot --> Hio["mpath-hio (ruineachd gun chòd hio, meadhan UDP/TCP is seòmar cruinneachaidh)"]
  Boot --> Obfs["mpath-obfs (milleadh sruth stèidhichte air ihash is dhi-sheirbheis còmhraidh O(1))"]
  Boot --> Punch["mpath-punch (strategan crith-geug dà-stac, DualStackProfile is co-òrdadair)"]
  Boot --> PubIp["mpath-pubip (lorg pùbail dà-stac, BT IPv6 DHT is èisteachd lìonra)"]
  Boot --> Ssh["mpath-ssh (sràidh smachd SSHv2 hio tùsail)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (parsachd DoH ioma-phrìomhach is cùrsair an-drona)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (màinia staid slighe-iomraidh gun I/O)"]
  Hio --> Ctl["mpath-ctl (stiùiradh smachd is comharran aonair)"]
  Hio --> Punch
  Hio --> Link["mpath-link (seòladh ceangail is AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion is liosta stàiteach ioma-stratega)"]

  Sim["mpath-sim (publish=false dàmhachadh lìonra air chòir is ri-leabhar ath-chleachd)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Co-òrdachadh Aghaidh-smachd is Pròiseas Crith-geug

Cha dh'fhaighnich `mpath-ctl` ach `mpath-codec` is `thiserror`, gun earrantas ri ro-innse NAT, stratega crith-geug no aghaidh-dàta. Tha gach seòrsa comharra a' sgaradh raon-rothail tro chuibheireachd teachdaireachd aonair `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }`:

- `0x0000..=0x00FF`: togail chòmhraidh is co-dhàimh mheat-fhiosrachaidh slighe-iomraidh
- `0x0100..=0x01FF`: malairt phròifil comas crith-geug is co-òrdachadh dìon-ath-bhualaidh dà-thasg
- `0x0200..=0x02FF`: comharran crith-geug ioma-phòrt Cone UDP co-obraicheach
- `0x0300..=0x03FF`: comharran crith-geug ro-mhaiseadh phòrtaidh NAT samh-chruthach is smuain
- `0x0400..=0x04FF`: comharran co-òrdachaidh fosgladh aig an aon àm TCP
- `0x8000..=0xFFFF`: leudachadh smachd gnàthachaidh ghnìomharachaidh aig a' mhullach

```mermaid
sequenceDiagram
  participant A as Nod A (mpath-hio / dàmhachadh)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Nod B

  A->>Ctl: cruthaich sràidh smachd ceangail (SSH stdio / ri-leabhar / ceangal dìreach)
  Ctl-->>B: stèidhich sràidh smachd dà-thaobhaiche earbsach
  Note over A,B: tha an t-slighe sheasmhach deiseil, faodar còmhraidh a chruthachadh tro RelayLink gun dàimh

  par Àm 1: malairt phròifil is co-dhàimh phàirtean (0x0100)
    A->>B: PunchProfile (NatType, seòlaidhean-lorgaidh, local_nonce)
    B->>A: PunchProfile (NatType, seòlaidhean-lorgaidh, remote_nonce)
  end
  Note over A,B: nuair a thòisicheas an dà phàrtaidh crith-geug aig an aon àm, brisear a' chùis-ghnìomhaidh gun staid a rèir local_nonce > remote_nonce

  alt ma tha na cumhaichean ceangail dhìreach coisrigte
    Note over A,B: tagh stratega a rèir mhaitrís NAT 9x9 (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: comharran cuairt co-obraicheach PunchStrategy::initiate
    B-->>A: PunchStrategy::respond freagairt is ceangal air sokairt ionadail
    A<-->B: lorg co-shamhachd air an aon làimhseach is dearbhadh PunchPacket
    Note over A,B: gluaisadh Vec<PunchedPath> gu co-chruinneachadh slighe-iomraidh mpath-core gun atharrachadh fd
  else ma bhuail balla samh-chruthach no leantainn slighe thar ùine
    Note over A,B: thig a-steach do leantainn is dìon liosta dhubha, cùm an t-slighe RelayLink mar shlaod
  end
```

## Dealbhadh Neo-sho-rudhailteach is Gun Chòd

- Gluasad ùghdarrachd stoidhche crìochnaichte: tha `AsyncLink<B: OwnedBuf>` a' tilleadh ùghdarras a' bhogha air an aon shlighe tro `send_to(dst, buf)` is `recv_from(buf)`, còmhla ri `SlabPage` is `LocalSlabPool` gus gun roinneachd nòimhidh a choileanta ann an staid sheasmhach, a' cumasachd malairt-fharsaing `UDP_SEGMENT` air Linux gu fèin-ghnàthach, a' ruith gu rèidh air Windows is macOS.
- Sgaradh aghaidh-smachd is aghaidh-dàta: tha `ControlBootstrap` is `ControlChannel` a' deàlladh a-mhàin ri cruthachadh comharra toiseach is sgeulachd teachdaireachd sgarraichte, a' freagairt ri SSH stdio, ri-leabhar, gluaisadh gnàthach no stiùiradh dìreach.
- Crith-geug samh-chruthach plug-in: tha `PunchStrategy<B, H>` a' cìseachd gu cothromach an taobh gnìomhach `initiate` is an taobh freagairt `respond`; tha strategan Cone, Sym (a' gabhail a-steach sreath sokairt EasyTier 84/25 is sprèadhadh pòrta LCG cyclus-làn) is fosgladh aig an aon àm TCP uile air an cur a-steach do `mpath-punch`; tha `DualStackProfile` a' farpais aig an aon àm air ceithir slighean neo-eisimeileach IPv4 pùbail, IPv6 pùbail, IPv4 còmhdaich/rinteanach (Tailscale / LAN) is IPv6 còmhdaich, an toiseach bhuaidh a stèidheachadh còmhraidh, na slighean eile a' cruinneachadh air loidhne gu teàrdach tro `HioMpPathAdder`; tha MTU slighe a' cleachdadh sgrùdadh eadar-dhealaichte a rèir sheòrsa IPv4 `1340->1472 B` is IPv6/còmhdaich `1200->1452 B`, còmhla ri dìon `dont_frag_ok`, sgàrradh ùmhaireachd RTT-dàite `EMSGSIZE` is dearbhadh dubh-fhuinneach sruth measgaichte airson ìsleachd is ath-lorg a rèir a dhìleab.
- Co-sgaoileadh neo-sho-rudhailteach slighe-iomraidh gun bhacadh is smachd chragaidh a rèir sruth: tha gach slighe bacadh air a fhalamhachadh gu neo-sho-rudhailteach le tasg TX neo-eisimeileach, a' toirt air falbh blocadh ceann-sreath slighe fhalamh; tha `StreamClass` a' sgaradh `Highspeed` (dì-cheangal gradient dà-mhoile is call nasrinnach, fuasgladh gnàthachadh trTCM sgaoilidh lortha airson luathachadh) airson sruthan trast-thacaidh àrd is sruthan aig a' cheannaich, a' sgaradh `Smooth` airson sruthan co-ghnàthaich cùl-taice, còmhla ri co-sgaoileadh RTT eadar-dhealaichte ECF/BLEST gus seachad air blocadh ath-òrduigh nuair a tha lìonra pùbail is tunail dà-mhoile ìosal a' ruith còmhla; tha fo-slighean TCP a' dearbhadh `RELIABLE_STREAM` a' leum a thar-ghluasad phacaid is smachd chragaidh dàrna cuid.

## Taghadh Dàmhachaidh Lìonra is Frèam Inneach

Mar a leanas coimeas nam planaichean dàmhachaidh lìonra cumanta ann an Rust:

| Plana                    | Mearachd obair                                                                     | Ìre freagarrach                                           | Freagairt ri `hio` is màinia staid gluasaid                                                                                                                                            |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Uaireadaire brìgheil dearbhte is caolasan a ghabhas cur ri chèile                  | Stac phrotacail UDP / QUIC                                | Tha an smuain as fhaisge, ach chan eil freagairt tùsail ri `AsyncLink<OwnedBuf>` is maitrís NAT slighe-iomraidh                                                                        |
| `turmoil`                | Goidheadh `tokio::net` le cur a-steach dà-mhoile is call-phasaidh                  | Seirbheisean sgarraichte Tokio                            | Ceangailte ri `tokio`, chan eil freagarrach airson gun I/O is `hio`                                                                                                                    |
| `madsim`                 | Cabhsag ruineachd Tokio is gabhail uaireadair is tùs nasrinnach                    | Deuchainn dearbhte cruinne-cè Tokio                       | Ceangal làidir ri `tokio`, a' toirt a-steach còplaigh ruineachd làidir                                                                                                                 |
| `Linkem`                 | `netns` Linux is cairt-lìonra brìgheil `netem` niùclais                            | Deuchainn stuth-dubh bith-eileamaid fìor Linux            | Leas air ùghdarras root Linux, chan urrainn ath-choileanta millid-rudha ionadail air macOS                                                                                             |
| [mpath-sim](./mpath-sim) | Uaireadaire tachartasan air chòir dearbhte, `LinkProfile` is NAT brìgheil 9-stàite | Niùclais phrotacail, inneal crith-geug is draibhear `hio` | Gun earrantas ruineachd air thairis, a' toirt taic ri ath-choileanta millid-rudha call-phasaidh lìonra farsaing taobh a-staigh 10s, sgaoilidh luaths bucan-tòcan ISP is crith-geug NAT |

Tha am pacaidean dàmhachaidh air `Cargo.toml` a shuidheachadh `publish = false`, tha duilgheadasan air an ath-choileanta is ceartachadh gu toisich oifline ann an [mpath-sim](./mpath-sim), an uairsin deuchainn fìor ioma-nod pùbail.

## Liosta Modulan

Tha 17 pacadh àrd-in-ghuaise anns an raobh-obrach, uile gu lèir a' cur an gnìomh nòimhidh `Arc` / `Mutex` / caochladair atomach is slighe stèidhichte `ihash` gu tur:

### Eadar-aghaidhean Bunasach is Ìre Phrotacail

- [mpath-codec](./mpath-codec): codair-dechodair dà-ghnèitheach, a' mìneachadh `Reader`, `Writer`, `Encode` is `Decode`.
- [mpath-link](./mpath-link): modail seòladh ceangail is bith-comas gun còplaigh ruineachd, a' mìneachadh `AsyncLink<B: OwnedBuf>` neo-sho-rudhailteach gun chòd.
- [mpath-ctl](./mpath-ctl): abstrachd sràidh smachd ceangail is comharran sgarraichte, a' mìneachadh `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` is `ControlMsg` ro-innseachaidh.
- [mpath-doh](./mpath-doh): parsach DoH RFC 8484 ioma-phrìomhach stèidhichte air `hio`, le liosta-dheù IP stiùiridh aig a' mhùch is thar oir, farpais-fochadh is cùrsair an-drona stèidhichte.
- [mpath-nat](./mpath-nat): modail `NatType` 9-stàite, codachd is dhechodachd STUN RFC 5389, `NatClassifier` is codachd is dhechodachd gun staid NAT-PMP (RFC 6886) / PCP (RFC 6887).
- [mpath-pubip](./mpath-pubip): lorg pùbail dà-stac IPv4 / IPv6, easbadh seòlaidhean còmhdaich (Tailscale/WireGuard) air slighean eadar-dhealaichte, DHT IPv6 Mainline BT (BEP 32 / BEP 42) is fosgailt fhuar earrannan oideachd àrd, èisteachd tachartas bhriseadh eadar-phlatafoirm is còrag SPSC eadar-nòtha.
- [mpath-obfs](./mpath-obfs): a' toirt taic do cheann-milleadh `ihash` luath (20 bhiot) is AEAD dealanach aon-shlighe `AES-128/256-GCM` / `AEGIS-128L` (32 bhiot), còmhla ri dhi-sheirbheis còmhraidh `O(1)` is uinneag-sgollaidh `2048`-bhiot an-dàibheadh.

### Smachd Chragaidh, Niùclais, Crith-geug is Ìre Ruineachd

- [mpath-cc](./mpath-cc): innsean smachd chragaidh ioma-stratega stèidhichte (tha `Congestion` a' togail `CoreState` roinn, a' còmhdach strategan `Highspeed`, `Smooth`, `Balanced`, `Fixed` is atharrachadh teàrdach).
- [mpath-core](./mpath-core): màinia staid ARQ slighe-iomraidh glan gun I/O, a' toirt raon àireimh phacaid neo-eisimeileach, lorg trèana ann an siabaid seòrsa-shiostach `FlightRing`, bhitt-mhàp sgollaidh `RecvBitmap`, `SNACK` 64-bhiot eadar-shlighe, `ACK_FREQUENCY` ìsleachd tricead, `SkipSeq` seirbheis-dhùn, `RELIABLE_STREAM` taobh-thairis, eagrachadh pacaidean-foirneachd beag is slighe gabhail gun chòd `on_datagram_bytes`.
- [mpath-punch](./mpath-punch): co-òrdachadh crith-geug dà-stac co-shamhach is cur an gnìomh ioma-stratega, le `DualStackProfile`, `PunchCoordinator` is strategan Cone UDP (`0x0200`), NAT samh-chruthach ro-mhaiseadh smuain (`0x0300`) is fosgladh aig an aon àm TCP (`0x0400`).
- [mpath-hio](./mpath-hio): ruineachd neo-sho-rudhailteach gun chòd aon-chridhe stèidhichte air `hio` is meadhan gluasaid, a' toirt `SlabPage`, `LocalSlabPool`, seirbheis is glacadh malairt-fharsaing is leasachadh `UDP_SEGMENT` / `ECN_ECT0`, ghear-dhath 4-ghnèis bhitt-mhàp `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` slighean dinimigeach teàrdach-is-glèidhteach is ath-ghabhail slòcaidhean slighe marbh is `MpShardHandle`.
- [mpath-boot](./mpath-boot): ìre stiùiridh ath-chleachdte crith-geug dà-stac 4-ràithe, farpais UDP, fosgladh aig an aon àm TCP, co-chruinneachadh teàrdach is siubhail, airson innealan mullach mar `msync` is `bbb` a cheangal gu dìreach.
- [mpath-ssh](./mpath-ssh): sràidh aghaidh-smachd SSHv2 neo-sho-rudhailteach tùsail stèidhichte air `hio`, gun ùghdarras a dh'fhorbair pròiseas `ssh` air thairis gus `ControlMsg` a ghluasad tro shruth stèidhichte.

### Teirminal Gnìomh, Innsean Co-ghnàthaich is Pacadh Dàmhachaidh

- [bbb-term](./bbb-term): màinia staid teirminal gun earrantas ruineachd (parsachd VT, àireamhachadh diofa grìleach Screen, dealach meudachaidh ANSI is innsean freagairt ro-mhaiseadh ionadail).
- [bbb](./bbb): teirminal eadar-phlatafoirm slighe-iomraidh lìonra-lag eadar-ghnìomhach is inneal cur an gnìomh àithne aon-linnte, a' cur crith-geug farsaing `mpath-boot`, freagairt ro-mhaiseadh `bbb-term` is ath-cheangal fèin-ghnàthach gun bhriseadh ri chèile.
- [msync](./msync): innsean co-ghnàthaich slighe-iomraidh luath meudachaidh stèidhichte air sgiathachd FastCDC, coimeas gearraidhean raon, stuthadh meudachaidh RTT-dàite, `Rc<[ChunkMeta]>` is `ComputePool` SPSC aghaidh gach niùclas, seachadach zstd gnàthach, stiùiradh smachd SSH, pùl ioma-phòrt stèidhichte air mearachd an t-siostaim obrachaidh is co-shamhachd UDP/TCP sgarraichte.
- [mpath-sim](./mpath-sim): pacaidean deuchainn dàmhachaidh lìonra tachartasan air chòir dearbhte, sgaoilidh luaths bucan-tòcan ISP, ri-leabhar ath-chleachd `ChannelData` `RelayLink`, NAT brìgheil 9-stàite is cur a-steach fàilligidh bho cheann gu ceann is deuchainn crith-geug NAT (`publish = false`).
