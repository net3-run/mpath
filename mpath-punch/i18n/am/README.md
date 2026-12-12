# ከራንታይም ጋር ያልተያያዘ የ NAT ፑንች ማስተባበር

`mpath-punch` ከ NAT በኋላ ሁለቱን መንገዶች ለማገናኘት ይሰራል፦ የሁለቱን ወገኖች የ NAT ዓይነትና ምርጫ አድራሻዎችን ይለዋወጣል፣ የቀጥታ ግንኙነት፣ ኮንስ፣ ሲሜትሪክ ወይም ሬሌይ ስትራቴጂን ይመርጣል፣ እናም የምርመራ ስኬት ከተጠቀመ በኋላ ለሴሽን በቀጥታ ሊሰጥ የሚችል ሊንክ ያቀርባል፤ UDP ሲገኝ ባለመቻል TCPን በተመሳሳይ ጊዜ ለመክፈት ይችላል።

crate ራሱ socketንና ሰዓትን አይነካም፤ ሁሉም I/O በ `PunchHost` ያልፋል፣ ሁሉም ሲግናል ደግሞ በ `PunchSignal` ይገባል። ስለዚህ ተመሳሳይ ስትራቴጂ በእውነተኛ `hio` ራንታይም [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ላይም ሆነ በዲተርሚኒስቲክ ሲሙሌተር [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) ውስጥ ሊሠራ ይችላል።

## አጠቃቀምና ኢንተርፌስ

```rust
//! የሁለቱን ወገኖች የ NAT ዓይነት መሠረት በማድረግ የፑንች ስትራቴጂን የመምረጥና የፑንች የምርመራ ግብደታዎችን የማረጋገጥ ምሳሌ።

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // ለኮንስ NAT ከግምት ሊወሰን በሚችል ሲሜትሪክ NAT ጋር ሲገናኝ የሲሜትሪክ ወገን ፖርት ትንበያን ይጠቀማል።
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // የምርመራ ፓኬቱ በቋሚ 32 ባይቶች ሲሆን magic እና CRC32 ትንታኔ ይዟል።
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // ተቃራኒው ወገን በራሱ nonce Pongን ይመልሳል።
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

ሙሉውን ኮድ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs) ላይ ያግኙ።

### የስትራቴጂ ምርጫ

`select_punch_method(local, remote)` የሁለቱን `NatType` ወደ `UdpNatClass` (`Open`፣ `Cone`፣ `EasySym`፣ `HardSym`፣ `Unknown`) ይቀይራል፣ ከዚያም በውሳኔ ሰንጠረዡ በመመርመር `PunchMethod`ን ያገኛል፦

- `Direct`፦ ሁለቱም ወገኖች በግልጽ ኔትወርክ ላይ ስለሆኑ በቀጥታ ይገናኛሉ።
- `Cone`፦ አንዱ ወገን Open ነው ወይም ሁለቱም Cone ናቸው።
- `SymToCone`፦ Cone እና ሲሜትሪክ ድምር።
- `BothEasySym`፦ ሁለቱም ወገኖች ትንበያ ሊደረግ የሚችል ስፍር ቁጥር ያለው ሲሜትሪክ NAT ናቸው።
- `TcpSimOpen`፦ UDP መንገዱ ሲገኝ ባለመቻል ጠርቂው `TcpPuncher`ን በተለየ ሁኔታ ይመርጣል፤ የውሳኔ ሰንጠረዡ ይህንን አያስመልስም።
- `RelayOnly`፦ አንዱ ወገን Unknown ወይም Hard Sym ነው፤ ስለዚህ በሬሌይ ብቻ መሄድ ይቻላል።

### `PunchProfile` እና ምርጫ አድራሻዎች

`PunchProfile` `nat`ን፣ የትንበያ ስፍር ቁጥር `stride`ን፣ ለግጭት ውሳኔ የሚያገለግል `nonce`ን፣ እንዲሁም እስከ `MAX_CANDIDATE_CNT` የሚደርሱ `Candidate`ዎችን ይይዛል። `Candidate` በ `LinkAddr`፣ በቅድሚያ እና በሪፍሌክሽን አድራሻ መሆኑ ይወሰናል። `Encode` / `Decode`ን ስለሚተገበር በቁጥጥር መልእክት payload ውስጥ በቀጥታ ሊካተት ይችላል።

### `PunchPacket`

ቋሚ 32 ባይቶች የሚሆነው የምርመራ ፓኬት፣ magic እና version ከተከተሉ በኋላ `kind` (`Ping` / `Pong`)፣ `flag`፣ `session_token`፣ `sender_nonce` እና `seq`ን በቅደም ተከተል ይይዛል፤ መጨረሻው ላይ ያሉት 4 ባይቶች CRC32 ናቸው።

- `ping(session_token, sender_nonce, seq)` የምርመራ መልእክትን ይፈጥራል።
- `pong(local_nonce)` መልስን ይፈጥራል።
- `encode_to(buf)` ወደ buf ይጽፋልና ርዝመቱን ይመልሳል።
- `decode_verify(pkt)` ርዝመቱን፣ magicን፣ versionን እና CRC32ን ያረጋግጣል።

### `PunchCoordinator`

አንድን የፑንች ሂደት ለማስተባበር የሚከተለው ሙሉ ሂደት ነው፦

- `negotiate(signal, local, req_id)` `PunchProfile`ዎችን ይለዋወጣል፣ በ `nonce` መጠን መሠረት `GlareRole`ን ይወስናል፣ እንዲሁም የርቀት profileን፣ የተመረጠውን methodንና roleን ይመልሳል።
- `run_strategy(peer_key, role, ctx, strategy)` በ backoff፣ በ blacklist እና በሲሜትሪክ ፑንች የመቋቋም ቁልፍ (mutual exclusion lock) መጠበቅ ስር ስትራቴጂውን ያፈጻፈሳል፣ እንዲሁም `Vec<PunchedPath>`ን ይመልሳል።

`resolve_glare` ዲተርሚኒስቲክ በአንድ ጊዜ የመጀመሪያ ውሳኔ ነው። `PunchBackoff` በክስተት ቁጥር መሠረት በኤክስፖነንሻል መልኩ ይዘጋል፣ `PunchBlacklist` ተከታታይ ክስተት ከተከተለ በኋላ ተቃራኒውን ወገን ለጊዜው ይከለክላል፣ `SymPunchLock` ደግሞ በአንድ ጊዜ አንድ ከባድ ሲሜትሪክ ፑንች ብቻ እንዲሠራ ያረጋግጣል።

### የተዋሃጁ ስትራቴጂዎች

- `ConePuncher`፦ ምርጫ አድራሻዎችን ከለዋወጠ በኋላ በሁለቱም አቅጣጫዎች የምርመራ መልእክቶችን ይልካል፤ ለ Cone NAT የሚስማማ ነው።
- `SymPuncher`፦ `sym_to_cone()` ለ Cone ከሲሜትሪክ ጋር ሲገናኝ ይጠቀማል፣ `both_easy_sym()` ደግሏ ሁለቱም ወገኖች ትንበያ ሊደረግ የሚችል ሲሜትሪክ NAT ሲሆን ይጠቀማል፤ በውስጡ `PortSpray`ን በትንበያ ፖርቶች አካባቢ ለመሰራጨት ይጠቀማል።
- `TcpPuncher`፦ ተመሳሳይ የአካባቢ ፖርትን ደጋግሞ በመጠቀም TCPን በተመሳሳይ ጊዜ ይክፈታል፣ እንዲሁም ግንኙነቱን ያረጋግጣል።

ሁሉም `PunchStrategy`ን ይተገበራሉ፤ `method`፣ `signal_range`፣ `initiate` እና `respond`ን ይሰጣሉ፣ እነሱንም `PunchCoordinator` ይጠቀማል።

### `PunchHost` እና `PunchSignal`

`PunchHost` I/Oንና ሰዓትን ያቀላል፦ bufferን ይሰጣል/ይመልሳል፣ UDPን ይያያዛል፣ የፖርት poolን ይያያዛል፣ TCPን በተመሳሳይ ጊዜ ይከፍታል፣ ይተኛል፣ የአሁኑን ጊዜ ያሳያል፣ የሪፍሌክሽን አድራሻን እና TTLን ያዘጋጃል። እውነተኛው አፈጻጸም በ `mpath-hio` ውስጥ ያሉት `HioPunchHost` እና `ObfsPunchHost` ሲሆኑ፣ የሲሙሌሽን አፈጻጸም ደግሞ `SimPunchHost` ነው።

`PunchSignal` የ `ControlMsg`ን ማስተላለፍና ማግኘት ብቻ ይጠይቃል። `CtlPunchSignal` ማንኛውንም `mpath_ctl::ControlChannel` ወደ ሲግናል ቻናል ማስተካከል ይችላል።

### ተዛማጅ crateዎች

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)፦ የ NAT ዓይነት እና የስፍር ቁጥር።
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl)፦ የቁጥጥር መልእክቶች እና የሲግናል ቻናሎች።
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)፦ የሊንክ እና አድራሻ አብስትራክሽኖች።
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)፡ እውነተኛ socket ሆስት።
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)፡ ተወሰነ ሆስት እና NAT ሲሙሌሽን።
