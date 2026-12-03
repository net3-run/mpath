# ባለብዙ-መንገድ ከባለብዙ-ተሽከርካሪ ማጓጓዝ አርኪቴክቸር

`mpath` ለከፍተኛ ግዴታ፣ ለከፍተኛ የፓኬት ኪዳት እና ለደካማ የሥራ ጥገት ከፈላ-ክፍፍል ነጻ ባለብዙ-መንገድ ማጓጓዝ ፕሮቶኮል ስታክ ሲሆን፣ `hio` የተጠባበቀ/የተዘጋ ድምፅ አሲንክሮነስ ማዕቀል እና ዜሮ-ኮፒ የቆጣጠሪ ማስተር ቀርፎት ይጠቀማል፤ የቁጥር ገጽ ማሰራት፣ NAT ግራፈት መገጫ፣ ባለብዙ-ተሽከርካሪ ስብሳቢ እና በስትሪም ጭፋን ቁጥር ወደ ተጣብቆ የሚሰሩ ክሬት ጥቅል ይለያያል።

## የሞዲዩል ወሰን እና የመተግበቢያ ስብጥ

```mermaid
flowchart TD
  App["ላይኛው አገልጋይ ወይም ብክነታዊ ማራኪያ"] --> Boot["mpath-boot (ባለ-ሁለት-ሸፋን 4 መንገድ መገጫ፣ STUN፣ TCP ተመሳሳይ-ጊዜ ክፈት እና መጠቀም ግብነት)"]
  Msync["msync (ባለብዙ-መንገድ ቅጽ-ለ-ቅጽ ሲንክሮናይዜሽን ግምገማ እና የወቅሮ ትእዛዝ)"] --> Boot
  Bbb["bbb (ከፈላ-ክፍፍል ባለብዙ-መንገድ ደካማ መራኪያ ተጠቃሚ፣ ልኬት ግምት እና ያልተገነዘበ መልሶ ማገናኘት)"] --> Boot
  Bbb --> BbbTerm["bbb-term (ጽሩ ግዚፍ መካኒዝም VT ማብራራት፣ ልዩነት ሲንክሮናይዜሽን እና ልኬት ግምት)"]
  Boot --> Hio["mpath-hio (hio ዜሮ-ኮፒ ራን-ታይም፣ UDP/TCP ተሽከርካሪ እና ማጣመር ገጽ)"]
  Boot --> Obfs["mpath-obfs (በ ihash ላይ የተመሠረተ ስትሪም ግላ-መጠበቅ እና O(1) ሲሴሽን መፍጠር)"]
  Boot --> Punch["mpath-punch (ባለ-ሁለት-ሸፋን መገጫ ፖሊሲ፣ DualStackProfile እና ኮርዲኔተር)"]
  Boot --> PubIp["mpath-pubip (ባለ-ሁለት-ሸፋን ነጻ መራኪያ ፍለጋ፣ BT IPv6 DHT እና የማራኪያ ምክትል)"]
  Boot --> Ssh["mpath-ssh (በአፈፃፀም hio SSHv2 ቁጥር መንገድ)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (ባለብዙ-ጥንካሬ DoH ማብራራት እና ከሱ-ጥገት ማጣሪያ)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O ባለብዙ-መንገድ ግዚፍ መካኒዝም)"]
  Hio --> Ctl["mpath-ctl (ቁጥር ግብነት እና ድምፅ ሳያን)"]
  Hio --> Punch
  Hio --> Link["mpath-link (ማራኪያ አድሮስ እና AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion እና ባለብዙ-ፖሊሲ ስታቲክ ኢንየም)"]

  Sim["mpath-sim (publish=false ደቀቕተኛ የማራኪያ ስዋር ወሳት እና መጠቀም ሪሌይ)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## የቁጥር ደረጃ ኮርዲኔሽን እና የመገጫ ሂደት

`mpath-ctl` `mpath-codec` እና `thiserror` ብቻ ሊጠቀም ስለሚችል፣ ከ NAT ምዕራጭ፣ የመገጫ ፖሊሲ ወይም የላፍፊተኛ ገጽ ጋር አይጣበቅም። የተለያዩ ሳያን በድምፅ ማስተገባራራሒ ማስተገባራራሒ `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` ወደ ልዩ መንገድ ይለያያል፦

- `0x0000..=0x00FF`፡ ሲሴሽን ጀምር እና ባለብዙ-መንገድ ሜታ-ማህበራዊ ውይይት
- `0x0100..=0x01FF`፡ የመገጫ አቅም ምስክር ልውጢግእ እና ሁለት-ጫፍ ከጣጣም-መደወር ኮርዲኔሽን
- `0x0200..=0x02FF`፡ Cone UDP ባለብዙ-ፖርት ከባድ መገጫ ሳያን
- `0x0300..=0x03FF`፡ ሲሜትሪክ NAT ፖርት ግምት እና የማከራ-ፍሪኩዌንሲ መገጫ ሳያን
- `0x0400..=0x04FF`፡ TCP ተመሳሳይ-ጊዜ ክፈት ኮርዲኔሽን ሳያን
- `0x8000..=0xFFFF`፡ ላይኛው አገልጋይ በራስ-ራስ የተፈጠረ ቁጥር መጠን

```mermaid
sequenceDiagram
  participant A as ኖድ A (mpath-hio / ስዋር ወሳት)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as ኖድ B

  A->>Ctl: የቁጥር መንገድ ማስረጃ (SSH stdio / ሪሌይ / ቀጥታ ግንኙነት)
  Ctl-->>B: ሁለት-አቅጣጫ ለማተግበር የሚችል የቁጥር መንገድ ማስፈር
  Note over A,B: የመጨረሻ መንገድ ዝግጁ ስለሆነ፣ በ RelayLink ዜሮ-ጠብቃ ሲሴሽን መፍጠር ይቻላል

  par ደረጃ 1፡ ምስክር ልውጢግእ እና ሚና ፍርድ (0x0100)
    A->>B: PunchProfile (NatType, ወሳኝ አድሮስ, local_nonce)
    B->>A: PunchProfile (NatType, ወሳኝ አድሮስ, remote_nonce)
  end
  Note over A,B: ሁለቱም በአንድ ጊዜ መገጫ ሲጀምሩ local_nonce > remote_nonce በግዚፍ-ነጻ ሁነት ከጣጣም-መደወር ባዶባብ ይለያያል

  alt ቀጥታ ግንኙነት ሁኔታ ሲሟላ
    Note over A,B: በ 9x9 NAT ማትሪክስ መሰረት ፖሊሲ መምረጥ (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate ከባድ ዘመን-ግድ ሳያን
    B-->>A: PunchStrategy::respond መልስ እና ንብረት ሶኬት ማጣብቅ
    A<-->B: ተመሳሳይ ሆንዴል ተጣብቆ ፍለጋ እና PunchPacket ማረጋገጥ
    Note over A,B: ዜሮ fd ልውጢግእ Vec<PunchedPath> ወደ mpath-core ባለብዙ-መንገድ ማጣመር
  else ሲሜትሪክ ግንዛ ዕጣት ወይም መንገድ ጊዜ-ፈርቃ መጥባበቅ
    Note over A,B: ወደ መጥባበቅ እና ናፋ-ወርቅ ማጠበኛ ግባት፣ RelayLink መጨረሻ መንገድ ማቆያ
  end
```

## አሲንክሮነስ እና ዜሮ-ኮፒ ዲዛይን

- የተጠባበቀ ቅፋል-ግብር፦ `AsyncLink<B: OwnedBuf>` በ `send_to(dst, buf)` እና `recv_from(buf)` ቅፋሉን በታመነው መንገድ ይመልሳል፤ በ `SlabPage` እና `LocalSlabPool` ጋር የሰፊ-ጊዜ ዜሮ ሄፕ ምርት ያሳካል፣ በ Linux ላይ `UDP_SEGMENT` ባትች-ሲንድ ያቀጥል፣ በ Windows እና macOS ላይ ያለ ችግር ይሠራል።
- የቁጥር ገጽ እና የላፍፊተኛ ገጽ መለያ፦ `ControlBootstrap` እና `ControlChannel` የመጀመሪያ ሳያን ማስረጃ እና ካልተጣበቁ መልእክቶችን ለመገባበር ብቻ ሲሆኑ፣ SSH stdio፣ ሪሌይ፣ በራስ-ራስ የተፈጠረ ፋብሪኬሽን ወይም ቀጥታ ግብነትን ያስተሟላሉ።
- ተመሳሳይ ተጣብቆ የሚሰሩ መገጫ፦ `PunchStrategy<B, H>` ዋነኛ ወገን `initiate` እና ተነቃሽ ወገን `respond`ን ወደ አንድ ይጣምራል፤ Cone፣ Sym (EasyTier 84/25 socket ሞገድ እና የሙሉ ዑደት LCG ፖርት ስፋት ጨምሮ) እና TCP ተመሳሳይ-ጊዜ ክፈት ፖሊሲዎች ሁሉም ወደ `mpath-punch` ይገባሉ፤ `DualStackProfile` ባለ-ሁለት-ሸፋን ነጻ መራኪያ IPv4፣ ነጻ መራኪያ IPv6፣ የክፍፍል/ውስጣዊ IPv4 (Tailscale / LAN) እና የክፍፍል IPv6 ማራኪያ አራት ነጻ መንገዶችን በተጣብቆ ያለፊት፣ የመጀመሪያው የሚገኘው ሲሴሽን ሲፈጠር የቀሩት መንገዶች በ `HioMpPathAdder` በሕይወት ግባት ይጣመራሉ፤ መንገድ MTU ከ IPv4 `1340->1472 B` እና IPv6/ክፍፍል መራኪያ `1200->1452 B` ጥቅል ፈላ ግምት ጋር ይለያያል፣ `dont_frag_ok` ማጠበኛ፣ `EMSGSIZE` ዜሮ RTT መኮማከል-ገደብ እና ተጣብቆ-ሰን ጫንታ ፍለጋ ከፈጣጠኝ-ጊዜ ለመቀነስ እንደሚፈለግ ይገምታል።
- አሲንክሮነስ ባለብዙ-መንገድ እና በስትሪም ጭፋን ቁጥር፦ እያንዳንዱ ትጥቀ መንገድ በንጽጽር TX ተግባር በአሲንክሮነስ ይታጠፋል፣ የድሙቅ መንገድ ራስ-ጫንታ መከላከል፤ `StreamClass` ከፍተኛ-ፍጥነት እና on-demand ስትሪሞችን `Highspeed` (ግዴታ ግፊት እና የዘወትር ኪዳት መለያ፣ trTCM ፍጥነት-ግድብ አስተጓጎሊ ግምት)፣ የጀርባ ሲንክሮናይዜሽን ስትሪሞችን `Smooth` ይሰጣል፣ ከ ECF/BLEST ልዩ-ገድ ጊዜ-ግድቅ ማስተካከያ ጋር ነጻ መራኪያ ከዝቅ-ግዴታ ማረጋቢያ ተጣብቆ መኖር በመስተጓጐዝ ከፈጣጠኝ ሳን ማድመጥ ይከላከላል፤ `RELIABLE_STREAM`ን ግለጿ ገብ። TCP ስብ-መንገድ የፓኬት ደጋ-ላኪ እና ከፉ-ጭፋን ቁጥር ይቀራረቃል።

## የማራኪያ ስዋር ወሳት ምርጫ እና ባህላዊ ፍሬምዋርክ

Rust ውስጥ ታዋቂ የማራኪያ ስዋር ወሳት መንገዶች ሁለገፍ፦

| መንገድ                     | የሥራ መካኒዝም                                             | የሚስፋ ደረጃ                         | ከ `hio` እና ማጓጓዝ ግዚፍ መካኒዝም ጋር ግባት                                                          |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | ጽንፈኛ ብክነታዊ ሰዓት እና ተጣብቆ የሚሰሩ ቅጽፍ                       | UDP / QUIC ፕሮቶኮል ስታክ             | ሀሳብ በጣም የቀረበ ሲሆን፣ `AsyncLink<OwnedBuf>` እና ባለብዙ-መንገድ NAT ማትሪክስን በአፈፃፀም አያስተጓጎል            |
| `turmoil`                | `tokio::net`ን በመያዝ ግዴታ እና ኪዳት መግባት                    | Tokio ወረርሠገዝ አገልግሎት              | ከ `tokio` ጋር የተሳሰረ ስለሆነ፣ ከ sans-I/O እና `hio` ጋር አይስማማ                                     |
| `madsim`                 | Tokio ራን-ታይምን በመተካት ሰዓት እና የዘወትር ምንጮችን መያዝ            | Tokio ቡድን ጽንፈኛ ሙከራ               | ከ `tokio` ጋር በጠንካራ ወሳብ ስለሆነ፣ ከፍተኛ የራን-ታይም ግክምት ያስገባዋል                                     |
| `Linkem`                 | Linux `netns` እና የሕዝቻ `netem` ብክነታዊ ናይትዋርክ ካርድ        | Linux እውነተኛ ባይናሪ-ብሎክስ ጫንታ        | ከ Linux root ማግኘት ጋር ጭፋን ስለሆነ፣ በ macOS በባይት-ሰከንድ ደረጃ ባይሠራ                                 |
| [mpath-sim](./mpath-sim) | ጽንፈኛ ደቀቕተኛ ክስተት ሰዓት፣ `LinkProfile` እና 9-ግዚፍ ብክነታዊ NAT | ፕሮቶኮል ሕዝቻ፣ መገጫ ገበያ እና `hio` ማዕቀል | ከውጭ ራን-ታይም ግክምት ሳይኖር፣ በ 10s ውስጥ በማይሰከንድ ደረጃ WAN ኪዳት፣ ISP ቶኬን ታት ፍጥነት-ግድብ እና NAT መገጫ ያፈጥራል |

ስዋር ወሳት ባክሔት በ `Cargo.toml` ውስጥ `publish = false` ሲገልጽ፣ ችግሮች በመጀመሪያ በ [mpath-sim](./mpath-sim) ውስጥ ከማራኪያ ራራ ተነጠቆ በመቀላቀል ማስተካከል፣ ከዚያ በብዙ መሳሪያዎች ላይ ነጻ መራኪያ ሙከራ።

## የሞዲዩል ዝርዝር

የሥራ ቦታ 17 ቡቅ የጭነት-ግባት ባክሔቶችን ጭነታውን አያኖርም፣ ሙሉ ዜሮ `Arc` / `Mutex` / አቶሚክ ተለዋዋጭ እና ሙሉ `ihash` ስታቲክ ግድብ ይጠቀማል፦

### መሠረታዊ ኢንተርፌስ እና ፕሮቶኮል ደረጃ

- [mpath-codec](./mpath-codec)፡ ባይናሪ ኮፒ ልቤ-ሰር፣ `Reader`፣ `Writer`፣ `Encode` እና `Decode`ን ይገልጻል።
- [mpath-link](./mpath-link)፡ ከራን-ታይም ግክምት ነፃ የማራኪያ አድሮስ እና አቅም ቢት ሞዴል፣ ዜሮ-ኮፒ አሲንክሮነስ `AsyncLink<B: OwnedBuf>`ን ይገልጻል።
- [mpath-ctl](./mpath-ctl)፡ ከሌሎች የተለየ የቁጥር ገጽ ማሰራት እና ሳያን መንገድ አብስትራክሽን፣ `ControlBootstrap`፣ `ControlChannel`፣ `PeerEndpoint` እና በክልል የተከፋፈለ `ControlMsg`ን ይገልጻል።
- [mpath-doh](./mpath-doh)፡ በ `hio` ላይ የተመሠረተ ባለብዙ-ጥንካሬ RFC 8484 DoH ማብራሪያ፣ ውስጣዊ እና ውጫዊ የቅዳሴ IP ነጭ ዝርዝር፣ የተጣበቁ ፍጥነት ሳይን እና ከሱ-ጥገት ማጣሪያ ያካተተ።
- [mpath-nat](./mpath-nat)፡ 9-ግዚፍ `NatType` ሞዴል፣ RFC 5389 STUN ኮፒ ልቤ-ሰር፣ `NatClassifier` እና NAT-PMP (RFC 6886) / PCP (RFC 6887) ከግዚፍ-ነጻ ኮፒ ልቤ-ሰር።
- [mpath-pubip](./mpath-pubip)፡ ባለ-ሁለት-ሸፋን ነጻ መራኪያ IPv4 / IPv6 ፍለጋ፣ የክፍፍል መራኪያ (Tailscale/WireGuard) አድሮስ ቅርጫ ማጣጣፊ፣ BT IPv6 Mainline DHT (BEP 32 / BEP 42) እና የዩኒቨርሲቲ መሳጠን ሞልድ-ጀምር፣ ከፈላ-ክፍፍል ማጣቀሻ ግንኙነት ተከታትያ እና ከኑክሊየስ-ተጣብቆ SPSC ማስተር።
- [mpath-obfs](./mpath-obfs)፡ ከፍተኛ-ፍጥነት `ihash` ግላ-መጠበቅ ራስ (20 ባይት) እና ባለ-አንድ-ጊዜ ሐርድዌር `AES-128/256-GCM` / `AEGIS-128L` AEAD (32 ባይት) ይደግፋል፣ ከ `O(1)` ሲሴሽን መፍጠር እና `2048` ቢት ምብራት ልጥቅ-ግድብ በጥብቅ።

### ጭፋን ቁጥር፣ ሕዝቻ፣ መገጫ እና ራን-ታይም ደረጃ

- [mpath-cc](./mpath-cc)፡ ባለብዙ-ፖሊሲ ስታቲክ ኢንየም ጭፋን ቁጥር ግምገማ (`Congestion` የተጋራ `CoreState`ን ያሳድጋል፣ `Highspeed`፣ `Smooth`፣ `Balanced`፣ `Fixed` ፖሊሲዎችን እና ብረታ-ለውጥን ያካትታል)።
- [mpath-core](./mpath-core)፡ ጽሩ sans-I/O ባለብዙ-መንገድ ARQ ግዚፍ መካኒዝም፣ ነጻ የፓኬት ቁጥር ስፋት፣ `FlightRing` ቋሚ-ገድፈት ቀለብ ላይ-መንገድ ምክትል፣ የምብራት ባይት-ማፕ `RecvBitmap`፣ ከመንገድ-ተጣብቆ 64-bit `SNACK`፣ `ACK_FREQUENCY` ቅናስ፣ `SkipSeq` ፈርቃ፣ `RELIABLE_STREAM` ማለፍ፣ ትንሽ ርቀት-ነጻ የመጨረሻ ፓኬት ጅማር እና `on_datagram_bytes` ዜሮ-ኮፒ ልቤ-ፈጠር መንገድ።
- [mpath-punch](./mpath-punch)፡ ባለ-ሁለት-ሸፋን ተጣብቆ መገጫ ኮርዲኔሽን እና ባለብዙ-ፖሊሲ ሥራ፣ `DualStackProfile`፣ `PunchCoordinator` እና Cone UDP (`0x0200`)፣ ሲሜትሪክ NAT ግምት ማከራ-ፍሪኩዌንሲ (`0x0300`)፣ TCP ተመሳሳይ-ጊዜ ክፈት (`0x0400`) ፖሊሲዎችን ያካትታል።
- [mpath-hio](./mpath-hio)፡ በ `hio` ላይ የተመሠረተ ከፕሮ-አንድ ዜሮ-ኮፒ አሲንክሮነስ ራን-ታይም እና ማጓጓዝ ተሽከርካሪ፣ `SlabPage`፣ `LocalSlabPool`፣ ባትች ስብሳቢ እና `UDP_SEGMENT` / `ECN_ECT0` አፊያ ማስተዳደር፣ 4-ደረጃ ባይት-ማፕ `MuxTimerWheel`፣ `HioUdpLink`፣ `TcpLink` / `TcpListener`፣ `HioPunchHost`፣ `HioMpMux`፣ `HioMpPathAdder` ብረታ-ግባት መንገድ እና ጦሮ መንገድ ንብረት ድጋሚ-ምርት እና `MpShardHandle`።
- [mpath-boot](./mpath-boot)፡ ተጠቅመው ማስቀመጥ የሚችል ባለ-ሁለት-ሸፋን 4 መንገድ መገጫ፣ UDP ፍጥነት ሳይን፣ TCP ተመሳሳይ-ጊዜ ክፈት፣ ብረታ-ግባት እና ሮምቪንግ ግብነት ደረጃ፣ ለ `msync` እና `bbb` ያሉ ላይኛዎችን ተግባራት በቀጥታ ለመገባት ያገለግላል።
- [mpath-ssh](./mpath-ssh)፡ በ `hio` በአፈፃፀም የተገለጸ አሲንክሮነስ SSHv2 የቁጥር ገጽ መንገድ፣ ውጫዊ `ssh` ፕሮሰስን ሳይፈጥር በመደበኛ ፈሳሽ `ControlMsg`ን ያስተላለፋል።

### ማጠቀም-ተገባሪ ጭማቂ፣ ሲንክሮናይዜሽን ግምገማ እና ስዋር ወሳት ባክሔት

- [bbb-term](./bbb-term)፡ ከራን-ታይም ግክምት ነፃ ጭማቂ ግዚፍ መካኒዝም (VT ማብራሪያ፣ Screen ግሪድ ልዩነት ግምገማ፣ ANSI ቅጽ-ለ-ቅጽ ማሳያ እና ልኬት ግምት ማሳሻ ግምገማ)።
- [bbb](./bbb)፡ ከፈላ-ክፍፍል ባለብዙ-መንገድ ደካማ መራኪያ መተግበሪያ-ጭማቂ እና አንድ-ሊን ትእዛዝ ማስፈጸሚያ መሳሪያ፣ ከ `mpath-boot` ሙሉ-መንገድ መገጫ፣ `bbb-term` ግምት ማሳሻ እና ያልተሰነፈበ ያውቶማቲክ ማገናኘት በጥብቅ።
- [msync](./msync)፡ በ FastCDC ቅርጫ፣ ስፋት ማጠቃለያ ማወዳደር፣ ዜሮ RTT ቅጽ-ለ-ቅጽ ቀጥታ-ግጣጥ፣ `Rc<[ChunkMeta]>` እና በፕሮ-አንድ SPSC `ComputePool`፣ ተጓዳኝ `zstd` ተጣብቆ ማስተላለፊያ፣ SSH ቁጥር ግብነት፣ የኦፕሬቲንግ ሲስተም ዘወትር-ግዢ ብዙ-ፖርት ፖል እና ከ UDP/TCP ወጥተኛ ውጤት ነፃ ያለ ባለብዙ-መንገድ ከፍተኛ-ፍጥነት ቅጽ-ለ-ቅጽ ሲንክሮናይዜሽን ግምገማ።
- [mpath-sim](./mpath-sim)፡ ጽንፈኛ ደቀቕተኛ ክስተት የማራኪያ ስዋር ወሳት፣ ISP ቶኬን ታት ፍጥነት-ግድብ፣ `ChannelData` መጠቀም-ሪሌይ `RelayLink`፣ 9-ግዚፍ ብክነታዊ NAT እና ከመጀመሪያ-ላይ-መጨረሻ ችግር መግባት እና NAT መገጫ ሙከራ ባክሔት (`publish = false`)።
