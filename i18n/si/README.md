# බහු-පථ බහු-වාහක පරිනමන අභිගම

`mpath` යනු ඉහළ ප්‍රවේණා, ඉහළ පැකට් අහිමි වීම සහ දුර්වල ගණනය සහමුල ප්‍රත්‍යාවලි නෝඩ් සඳහා ස්වාධීන බහු-පථ පරිනමන ප්‍රොටෝකෝල ස්ථූපයකි; `hio` සම්පූර්ණ/තෘප්ති සම්භව ඒකාබද්ධ අසිංක්‍රීය ධාවක සහ ශුන්‍ය-පිණිහි බෆර් ශීඝ්‍රය භාවිතා කර, පාලන තල සම්බන්ධය, NAT ආදාර පෙරහිණි, බහු-වාහක ප්‍රේෂණ/ග්‍රහණ සහ ප්‍රවාහ-පරිදක්ෂ ඉරිතය පාලනය යන දේ වෙන් කළ සාකා ස්වාධීන crate ක්‍රමලේඛයක් ලෙස සකසා ඇත.

## මාදිලි සීමාව සහ අවලම්බන ආකාරය

```mermaid
flowchart TD
  App["ඉහළ යෙදුම් හෝ අතථ්‍ය ජාලය"] --> Boot["mpath-boot (ද්වි-ස්ටැක් 4 ආධාරක පෙරහිණි, STUN, TCP ඒකාබද්ධ විවෘතනය සහ පුනරාවර්තණ ආරම්භය)"]
  Msync["msync (බහු-පථ ඉන්ක්‍රිමන්ටල් සමමිතික භවනය සහ කමන්ඩ් රේඛාව)"] --> Boot
  Bbb["bbb (ප්‍රත්‍යාවලි බහු-පථ දුර්වල ජාල අවසන්ය, ප්‍රාදේශීය අනාවැකිය සහ අභිනන්දන රහිත ප්‍රති-සම්බන්ධය)"] --> Boot
  Bbb --> BbbTerm["bbb-term (ශුද්ධ තත්ත්ව යන්ත්‍රය VT විශ්ලේෂණය, වෙනස සමමිතික භවනය සහ ප්‍රාදේශීය අනාවැකිය)"]
  Boot --> Hio["mpath-hio (hio ශුන්‍ය-පිණිහි ධාවකය, UDP/TCP වාහක සහ සංයුජන ත්‍රාලය)"]
  Boot --> Obfs["mpath-obfs (ihash මත පදනම් වූ ප්‍රවාහ සංකීර්ණකරණය සහ O(1) සංවාද විමුක්තිය)"]
  Boot --> Punch["mpath-punch (ද්වි-ස්ටැක් පෙරහිණි ව්‍යාපෘතිය, DualStackProfile සහ සමපාලකය)"]
  Boot --> PubIp["mpath-pubip (ද්වි-ස්ටැක් සාමාන්‍ය ජාල අනාවැකිය, BT IPv6 DHT සහ ජාල නිරීක්ෂණය)"]
  Boot --> Ssh["mpath-ssh (මූලික hio SSHv2 පාලන ආධාරක)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (බහු-උත්සාහ DoH විවරණය සහ විෝජන පාලන)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O බහු-පථ තත්ත්ව යන්ත්‍රය)"]
  Hio --> Ctl["mpath-ctl (පාලන ආරම්භය සහ ඒකාබද්ධ සංඥා)"]
  Hio --> Punch
  Hio --> Link["mpath-link (පණිවුඩ ලේඛනය සහ AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (ඉරිතය සහ බහු-ව්‍යාපෘති ස්ථාවර ඒකක)"]

  Sim["mpath-sim (publish=false විරාජිත ජාල අනුකරණය සහ පුනරාවර්තණ මධ්‍යස්ථ)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## පාලන ත්‍රාලය සමපාලනය සහ පෙරහිණි ප්‍රවාහය

`mpath-ctl` භාවිතා කරන්නේ `mpath-codec` සහ `thiserror` අවලම්බන පමණි; NAT වර්ගීකරණය, පෙරහිණි ව්‍යාපෘති හෝ දත්ත ත්‍රාලය සමඟ සම්බන්ධ නොවේ. විවිධ සංඥා ඒකාබද්ධ පණිවුඩ ස්කන්ධ `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` මගින් වෙන් කළ මාර්ග ස්පන්දුවෙන් කළමනාකරණය කෙරේ:

- `0x0000..=0x00FF`: සංවාද ආරම්භය සහ බහු-පථ මූලික තොරතුරු සාමූහිකය
- `0x0100..=0x01FF`: පෙරහිණි හැකියා වර්ගීකරණය සහ ද්වි-පත්‍ර ප්‍රති-සම්බන්ධතාව සමපාලනය
- `0x0200..=0x02FF`: Cone UDP බහු-පෝර්ට් සහය පෙරහිණි සංඥා
- `0x0300..=0x03FF`: සමමිතික NAT පෝර්ට් අනාවැකිය සහ ස්කෑන්-ප්‍රේෂණ පෙරහිණි සංඥා
- `0x0400..=0x04FF`: TCP ඒකාබද්ධ විවෘතන සමපාලන සංඥා
- `0x8000..=0xFFFF`: ඉහළ ත්‍රාල ස්වාධීන පාලන ප්‍රසාරණය

```mermaid
sequenceDiagram
  participant A as නෝඩ් A (mpath-hio / අනුකරණය)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as නෝඩ් B

  A->>Ctl: සම්බන්ධතා පාලන ආධාරක සැකසීම (SSH stdio / මධ්‍යස්ථ / සෘජු)
  Ctl-->>B: ද්වි-දිශානුතා ස්ථාවර පාලන ආධාරක සැකසීම
  Note over A,B: අවම මාර්ගය සූදානම්, RelayLink මගින් ශුන්‍ය-ප්‍රථාන සංවාද සැකසිය හැක

  par අවස්ථාව 1: වර්ගීකරණ සිදුවීම සහ ධුරය තීරණය (0x0100)
    A->>B: PunchProfile (NatType, උන්දර්ග ලේඛන, local_nonce)
    B->>A: PunchProfile (NatType, උන්දර්ග ලේඛන, remote_nonce)
  end
  Note over A,B: දෙපාර්තීන් එකවර පෙරහිණි ආරම්භ කිරීමේදී local_nonce > remote_nonce අනුව අතර්-ස්ථිති ප්‍රති-සම්බන්ධතාව ආරක්ෂාව

  alt සෘජු කොන්දේසි පූර්ණ වේ
    Note over A,B: 9x9 NAT න්‍යාසය අනුව ව්‍යාපෘතිය තේරී (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate සහය ආරම්භ සංඥා
    B-->>A: PunchStrategy::respond ප්‍රතිචාර සහ ප්‍රාදේශීය සොකට් බැඳීම
    A<-->B: සමාන හැන්ඩල් ආකෘතික පරීක්ෂාව සහ PunchPacket තහවුරු කිරීම
    Note over A,B: ශුන්‍ය fd මාරු වීම Vec<PunchedPath> mpath-core බහු-පථ එකතු කිරීමට
  else සමමිතික බාධක අවහිර හෝ මාර්ග ප්‍රති-පැනීම
    Note over A,B: ප්‍රති-පැනීම සහ පෙරතරු ලේඛන ආරක්ෂාවට ඇතුළු වේ, RelayLink අවම මාර්ගය පවත්වා ගනී
  end
```

## අසිංක්‍රීය සහ ශුන්‍ය-පිණිහි නිර්මාණය

- සම්පූර්ණය මූල්‍ය හුවමාරු: `AsyncLink<B: OwnedBuf>` `send_to(dst, buf)` සහ `recv_from(buf)` මගින් බෆර් මූල්‍යය මුල් මාර්ගයෙන් ආපසු ලබා දෙන අතර, `SlabPage` සහ `LocalSlabPool` එක්කට ස්ථාවර ශුන්‍ය-ද්‍රොෂ්ට අව්කාශනය ලබා දෙන අතර, Linux හි `UDP_SEGMENT` ස්වයංක්‍රීයව සක්‍රීය වන අතර, Windows සහ macOS හි නොපිහිදුමින් ක්‍රියාත්මක වේ.
- පාලන තල සහ දත්ත තල වෙන් කිරීම: `ControlBootstrap` සහ `ControlChannel` මූලික සංඥා සම්බන්ධය සහ අවලම්බන රහිත පණිවුඩ බෙදාහැරීම ට පමණක් වගකිව යුතු අතර, SSH stdio, මධ්‍යස්ථ, ස්වාධීන පරිනමනය හෝ සෘජු ආරම්භයට සුදුසුය.
- සමමිතික, ප්ලග් කළ හැකි hole punching: `PunchStrategy<B, H>` ආරම්භක පැත්තේ `initiate` සහ ප්‍රතිචාර පැත්තේ `respond` ඒකාකාරව ආවරණය කරයි; Cone, Sym (EasyTier 84/25 socket අරාව සහ සම්පූර්ණ චක්‍ර LCG port spraying ඇතුළුව) සහ TCP simultaneous open උපාය සියල්ල `mpath-punch` තුළට ඒකාබද්ධ කර ඇත; `DualStackProfile` public IPv4, public IPv6, overlay/private IPv4 (Tailscale / LAN) සහ overlay IPv6 යන ස්වාධීන නාලිකා හතර එකවර තරඟ කරවන අතර, පළමු සාර්ථක නාලිකාවෙන්ම සැසිය ස්ථාපිත වී, ඉතිරි නාලිකා `HioMpPathAdder` හරහා සජීවීව hot aggregate වේ; path MTU සඳහා IPv4 `1340->1472 B` සහ IPv6/overlay `1200->1452 B` පවුල් වෙන් කොට probing කරන අතර, `dont_frag_ok` ආරක්ෂාව, `EMSGSIZE` මගින් ශුන්‍ය RTT ඉහළ සීමාව හිරිකිත් කිරීම සහ mixed-flow black-hole detection ඒකාබද්ධ කර, අවශ්‍ය පරිදි අඩු මට්ටමකට ගෙන නැවත probing කරයි.
- අසිංක්‍රීය, අවහිර නොවන බහු-පථ සහ ප්‍රවාහය අනුව congestion scheduling: අවහිර වූ සෑම මාර්ගයක්ම ස්වාධීන TX කාර්යයක් මගින් අසිංක්‍රීයව හිස් කරන නිසා මන්දගාමී මාර්ගවල head-of-line blocking ඉවත් වේ; `StreamClass` ඉහළ throughput සහ on-demand ප්‍රවාහ සඳහා `Highspeed` (ප්‍රමාද ප්‍රවණතාව සහ අහඹු packet loss වෙන් කිරීම, trTCM rate limiting සඳහා adaptive unlock reprobing) ලබා දෙන අතර, පසුබිම් සමමුහුර්ත ප්‍රවාහ සඳහා `Smooth` ලබා දෙයි; ඊට අමතරව ECF/BLEST විෂම RTT scheduling මගින් public network සහ low-latency tunnel එකට ධාවනය කිරීමෙන් ඇතිවන reordering blocking වළක්වයි; `RELIABLE_STREAM` ලෙස ප්‍රකාශිත TCP උප-මාර්ග packet-level retransmission සහ දෙවන congestion control මඟ හරිති.

## ජාල අනුකරණය තේරීම සහ ආවේණික රාමුව

Rust හි ප්‍රසිද්ධ ජාල අනුකරණය විසඳුම් සාමූහිකය පහත දැක්වේ:

| විසඳුම                   | ක්‍රියා කාරණා පදනම                                                | යුක්තිය වෘත්තීය පිටත                               | `hio` සහ පරිනමන තත්ත්ව යන්ත්‍රය සමඟ ගැලපුම                                                                                               |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | නිශ්චිත අතථ්‍ය කාලය සහ සංයුජන ඉල්ලීම්                             | UDP / QUIC ප්‍රොටෝකෝල ස්ථූප                        | අදහස ඉතා සමීපයි, නමුත් `AsyncLink<OwnedBuf>` සහ බහු-පථ NAT න්‍යාසයට මූලිකව ගලා නොයයි                                                     |
| `turmoil`                | `tokio::net` අවහිර කර ප්‍රවේණා සහ අහිමි පැකට් යොදන                | Tokio බෙදූ සේවා                                    | `tokio` සමඟ බැඳී ඇත, sans-I/O සහ `hio` සඳහා යුක්තික නොවේ                                                                                 |
| `madsim`                 | Tokio ධාවකය මාරු කර කාලය සහ අහඹු උරම හැරයි                        | Tokio සමූහය නිශ්චිත පරීක්ෂණ                        | `tokio` ඉතා ශක්තියෙන් බැඳී ඇත, ඉතා ගුරුත්ව ධාවකය අවලම්බනය ගෙන එයි                                                                        |
| `Linkem`                 | Linux `netns` සහ කර්ණේල් `netem` අතථ්‍ය ජාල කාඩ්                  | Linux සැබෑ ද්වි-අභ්‍යන්තර කළු-පෙට්ටි පීඩන පරීක්ෂණ  | Linux root අයිතිය ඉල්ලා සිටී, macOS ප්‍රාදේශීය මිලි-තත්ත්වය ප්‍රති-නිෂ්පාදනය කළ නොහැක                                                    |
| [mpath-sim](./mpath-sim) | නිශ්චිත විරාජිත චයිතිය කාලය, `LinkProfile` සහ 9-තත්ත්ව අතථ්‍ය NAT | ප්‍රොටෝකෝල කර්ණේල්, පෙරහිණි යන්ත්‍රය සහ `hio` ධාවක | ශුන්‍ය බාහිර ධාවකය අවලම්බනය, වි. ත්. 10s තුළ මිලි-තත්ත්වය ගුවන් ජාල අහිමි පැකට්, ISP ටෝකන් බාඩ්ක අව්‍යසා සහ NAT පෙරහිණි ප්‍රති-නිෂ්පාදනය |

අනුකරණ package එක `Cargo.toml` හි `publish = false` ලෙස සකසා ඇත; ගැටලු පළමුව [mpath-sim](./mpath-sim) තුළ offline ලෙස reproduce කර නිවැරදි කර, පසුව බහු-යන්ත්‍ර public network මත සැබෑ පරීක්ෂණ සිදු කරයි.

## මාදිලි ලැයිස්තුව

workspace එකේ ඉහළ cohesion ඇති packages 17ක් අඩංගු වන අතර, ශුන්‍ය `Arc` / `Mutex` / atomic variables සහ සම්පූර්ණ `ihash` static gate සියල්ලම සක්‍රීය කර ඇත:

### මූලික අන්තර්මුහුරු සහ ප්‍රොටෝකෝල ත්‍රාලය

- [mpath-codec](./mpath-codec): binary codec එකක් වන අතර, `Reader`, `Writer`, `Encode` සහ `Decode` නිර්වචනය කරයි.
- [mpath-link](./mpath-link): runtime coupling නැති link address සහ capability-bit ආකෘතියක් වන අතර, ශුන්‍ය-පිටපත් අසිංක්‍රීය `AsyncLink<B: OwnedBuf>` නිර්වචනය කරයි.
- [mpath-ctl](./mpath-ctl): වෙන් කළ control-plane සම්බන්ධතා ස්ථාපනය සහ signaling channel abstraction එකක් වන අතර, `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` සහ වසම් වෙන් කළ `ControlMsg` නිර්වචනය කරයි.
- [mpath-doh](./mpath-doh): `hio` මත පදනම් වූ බහු-මූලාශ්‍ර RFC 8484 DoH resolver එකක් වන අතර, දේශීය/විදේශීය bootstrap IP whitelist, hedged racing සහ poisoning filtering එකට ඇතුළත් කර ඇත.
- [mpath-nat](./mpath-nat): තත්ත්ව 9ක `NatType` ආකෘතිය, RFC 5389 STUN codec, `NatClassifier` සහ NAT-PMP (RFC 6886) / PCP (RFC 6887) සඳහා stateless codec සපයයි.
- [mpath-pubip](./mpath-pubip): ද්වි-ස්ටැක් සාමාන්‍ය ජාල IPv4 / IPv6 අනාවැකිය, ආවරණ ජාල (Tailscale/WireGuard) ලේඛන වෙන් කළ ඉදිරි විභාගය, BT IPv6 Mainline DHT (BEP 32 / BEP 42) සහ විශ්ව විද්‍යාල් පිටපත් ශීත ආරම්භය, ප්‍රත්‍යාවලි විභාග ඉදිරි සිදුවීම් නිරීක්ෂණය සහ බහු-කර්ණ SPSC අවශෝෂණය.
- [mpath-obfs](./mpath-obfs): අතිවේග `ihash` obfuscation header (බයිට් 20) සහ single-pass hardware `AES-128/256-GCM` / `AEGIS-128L` AEAD (බයිට් 32) සඳහා සහාය දෙන අතර, `O(1)` session demultiplexing සහ `2048`-බිට් sliding-window anti-replay ඒකාබද්ධ කරයි.

### ඉරිතය පාලනය, කර්ණේල්, පෙරහිණි සහ ධාවක ත්‍රාලය

- [mpath-cc](./mpath-cc): බහු-උපාය static-enum congestion control engine එකකි (`Congestion` බෙදාගත් `CoreState` ඉහළ නංවන අතර, `Highspeed`, `Smooth`, `Balanced`, `Fixed` උපාය සහ hot switching ආවරණය කරයි).
- [mpath-core](./mpath-core): පිරිසිදු sans-I/O බහු-පථ ARQ state machine එකක් වන අතර, ස්වාධීන packet-number spaces, `FlightRing` ස්ථාවර-දිග ring in-flight tracking, sliding bitmap `RecvBitmap`, මාර්ග-හරහා 64-bit `SNACK`, `ACK_FREQUENCY` අඩු කිරීම, `SkipSeq` retirement, `RELIABLE_STREAM` bypass, micro-redundant tail-packet cloning සහ `on_datagram_bytes` ශුන්‍ය-පිටපත් receive path සපයයි.
- [mpath-punch](./mpath-punch): dual-stack concurrent hole-punching coordination සහ බහු-උපාය ක්‍රියාත්මක කිරීමක් වන අතර, `DualStackProfile`, `PunchCoordinator` සහ Cone UDP (`0x0200`), symmetric NAT predictive scanning (`0x0300`), TCP simultaneous open (`0x0400`) උපාය එකට ඇතුළත් කර ඇත.
- [mpath-hio](./mpath-hio): `hio` මත පදනම් වූ තනි-core ශුන්‍ය-පිටපත් අසිංක්‍රීය runtime සහ transport carrier එකක් වන අතර, `SlabPage`, `LocalSlabPool`, batch send/receive සහ `UDP_SEGMENT` / `ECN_ECT0` offload, මට්ටම් 4ක bitmap `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` මගින් dynamic hot path addition සහ dead-path slot reclamation, එමෙන්ම `MpShardHandle` සපයයි.
- [mpath-boot](./mpath-boot): නැවත භාවිත කළ හැකි dual-stack නාලිකා 4ක hole punching, UDP racing, TCP simultaneous open, hot aggregation සහ roaming bootstrap ස්ථරයක් වන අතර, `msync` සහ `bbb` වැනි ඉහළ-මට්ටමේ මෙවලම් සෘජුවම සම්බන්ධ විය හැක.
- [mpath-ssh](./mpath-ssh): `hio` මත native ලෙස ක්‍රියාත්මක කළ අසිංක්‍රීය SSHv2 control-plane channel එකක් වන අතර, බාහිර `ssh` process එකක් spawn නොකර standard streams හරහා `ControlMsg` සම්ප්‍රේෂණය කළ හැක.

### යෙදුම් අවසන්ය, සමමිතික භවනය සහ අනුකරණය පැකට්

- [bbb-term](./bbb-term): ධාවකය අවලම්බන රහිත අවසන්ය තත්ත්ව යන්ත්‍රය (VT විශ්ලේෂකය, Screen දැල වෙනස ගණනය, ANSI ඉන්ක්‍රිමන්ටල් විචිත්‍රණය සහ ප්‍රාදේශීය අනාවැකිය ප්‍රති-ප්‍රේෂණය යන්ත්‍රය).
- [bbb](./bbb): cross-platform බහු-පථ weak-network interactive terminal සහ single-line command execution tool එකක් වන අතර, `mpath-boot` සම්පූර්ණ-නාලිකා hole punching, `bbb-term` predictive echo සහ seamless automatic reconnection ඒකාබද්ධ කරයි.
- [msync](./msync): FastCDC chunking, range-digest comparison, ශුන්‍ය RTT incremental direct push, `Rc<[ChunkMeta]>` සහ core එකකට SPSC `ComputePool`, adaptive `zstd` passthrough, SSH control bootstrap, මෙහෙයුම් පද්ධතියේ randomized fixed multi-port pool සහ වෙන් කළ UDP/TCP concurrency මත පදනම් වූ බහු-පථ අධිවේග incremental synchronization engine එකකි.
- [mpath-sim](./mpath-sim): deterministic discrete-event network simulation, ISP token-bucket rate limiting, `ChannelData` multiplexed relay `RelayLink`, තත්ත්ව 9ක virtual NAT සහ end-to-end fault injection එමෙන්ම NAT hole-punching test package එකකි (`publish = false`).
