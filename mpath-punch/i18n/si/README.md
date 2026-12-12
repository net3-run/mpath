# ක්‍රියාකාරී කාලයට අදාළ නොවන NAT පන්චින් සම්බන්ධීකරණය

`mpath-punch` විසින් NAT පසුපස දෙපාර්ශ්වයේ පාර දෙක එකිනෙක සම්බන්ධ කිරීමට වගකී: දෙපාර්ශ්වයේ NAT වර්ග සහ අපේක්ෂිත ලිපින හුවමාරු කර, සෘජු, කෝනික, සමමිතික හෝ මැදිහත්කරු උපාය තෝරාගෙන, සොයා බැලීම සාර්ථක වූ පසු සැසියට කෙළින් භාර දිය හැකි සබැඳිය ලබා දෙයි; UDP භාවිතා කළ නොහැකි විට TCP එකවේලා විවෘත කිරීමට මාරු විය හැකිය.

crate එකම socket සහ කාලය සමඟ සම්බන්ධ නොවේ; සියලු I/O `PunchHost` හරහා සිදු වන අතර, සියලු සංඥා `PunchSignal` හරහා ඇතුළත් කෙරේ. එබැවින් එකම උපාය සැකැස්ම සැබෑ `hio` ක්‍රියාකාරී පරිසරයේ [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) මතද, නියතික අනුකරණය [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) තුළද ක්‍රියාත්මක කළ හැකිය.

## භාවිතය සහ අතුරුමුහුණත්

```rust
//! දෙපාර්ශ්වයේ NAT වර්ග අනුව පන්චින් උපාය තෝරා, පන්චින් සොයා බැලීමේ පැකට් පරීක්ෂා කිරීම පෙන්වා දෙයි.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // කෝනික NAT සහ පුරෝකථනීය සමමිතික NAT සඳහා සමමිතික පාර්ශ්වයේ පෝට් පුරෝකථනය භාවිත කරයි
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // සොයා බැලීමේ පැකට් ස්ථාවර 32 බයිට් වන අතර, magic සහ CRC32 පරීක්ෂාව සහිතය
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // අනෙක් පාර්ශ්වය තමන්ගේම nonce සහිත Pong පිළිතුරු දෙයි
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

සම්පූර්ණ කේතය [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs) හි දැක්වේ.

### උපාය තෝරාගැනීම

`select_punch_method(local, remote)` දෙපාර්ශ්වයේ `NatType` `UdpNatClass` ලෙස සංක්ෂේප කරයි (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), ඉන්පසු තීරණ වගුවෙන් `PunchMethod` ලබා ගනී:

- `Direct`: දෙපාර්ශ්වයම පොදු ජාලයේ පිහිටන බැවින් කෙළින් සම්බන්ධ කරයි.
- `Cone`: එක් පාර්ශ්වයක්වත් විවෘත වූවා නම් හෝ දෙපාර්ශ්වයම කෝනික වූවා නම්.
- `SymToCone`: කෝනික සහ සමමිතික සංයෝජනය.
- `BothEasySym`: දෙපාර්ශ්වයම පුරෝකථනීය පියවරක් සහිත සමමිතික NAT වේ.
- `TcpSimOpen`: UDP පාර අනුප්‍රවේශයට නොලැබෙන විට කැඳවුම්කරු විසින් වෙනම `TcpPuncher` තෝරාගනී; තීරණ වගුව මෙය ආපසු නොදෙයි.
- `RelayOnly`: එක් පාර්ශ්වයක්වත් නොදන්නා හෝ දැඩි සමමිතික වූවා නම්, මැදිහත්කරු හරහා පමණක් යා හැකිය.

### `PunchProfile` සහ අපේක්ෂිත ලිපින

`PunchProfile` තුළ `nat`, පුරෝකථන පියවර `stride`, ගැටුම් තීරණය සඳහා `nonce`, සහ වැඩිම වශයෙන් `MAX_CANDIDATE_CNT` කී `Candidate` ඇතුළත් වේ. `Candidate` යනු `LinkAddr`, ප්‍රමුඛතාව සහ පරාවර්තිත ලිපිනයක් දැයි සමන්විත වේ. `Encode` / `Decode` ක්‍රියාත්මක කර ඇති බැවින් කෙළින්ම පාලන පණිවිඩයේ දරාගැනීමට ඇතුළත් කළ හැකිය.

### `PunchPacket`

ස්ථාවර 32 බයිට් සොයා බැලීමේ පැකට්: magic සහ සංස්කරණයෙන් පසු `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq` අනුපිළිවෙළින් ඇතුළත් වන අතර, අවසානයේ බයිට් 4 CRC32 සඳහා වේ.

- `ping(session_token, sender_nonce, seq)` සොයා බැලීමක් ජනනය කරයි.
- `pong(local_nonce)` පිළිතුරක් ජනනය කරයි.
- `encode_to(buf)` ලිවීමෙන් පසු දිග ආපසු ලබා දෙයි.
- `decode_verify(pkt)` දිග, magic, සංස්කරණය සහ CRC32 පරීක්ෂා කරයි.

### `PunchCoordinator`

එක් පන්චින් සම්බන්ධීකරණයක සම්පූර්ණ ක්‍රියාවලිය:

- `negotiate(signal, local, req_id)` `PunchProfile` හුවමාරු කර, `nonce` අගය අනුව `GlareRole` නිර්ණය කර, දුරස්ථ profile, තෝරාගත් උපාය සහ භූමිකාව ආපසු ලබා දෙයි.
- `run_strategy(peer_key, role, ctx, strategy)` පසුබැසීම, කළු ලැයිස්තුව සහ සමමිතික පන්චින් අන්තර්විරෝධී අගුළු යටතේ උපාය ක්‍රියාත්මක කර, `Vec<PunchedPath>` ආපසු ලබා දෙයි.

`resolve_glare` නියතික වන එකවර ආරම්භ තීරණයකි. `PunchBackoff` අසාර්ථක වීම් සංඛ්‍යාව අනුව ඝාතීය පසුබැසීමක් සිදු කරයි, `PunchBlacklist` අඛණ්ඩ අසාර්ථක වීම් පසු අනෙක් පාර්ශ්වය තාවකාලිකව තහනම් කරයි, `SymPunchLock` එකම වේලාවේ බර සමමිතික පන්චින් එකක් පමණක් ක්‍රියාත්මක වන බව සහතික කරයි.

### ඇතුළත් කර ඇති උපාය

- `ConePuncher`: අපේක්ෂිත ලිපින හුවමාරු කළ පසු දෙපාර්ශ්වයෙන්ම සොයා බැලීම් යවයි; කෝනික NAT සඳහා සුදුසුය.
- `SymPuncher`: `sym_to_cone()` කෝනික සහ සමමිතික සංයෝජනය සඳහා, `both_easy_sym()` දෙපාර්ශ්වයම පුරෝකථනීය සමමිතික වූ විට භාවිත කරයි; අභ්‍යන්තරයේ `PortSpray` භාවිතයෙන් පුරෝකථිත පෝට් අසල පෝට් ප්‍රමාණයක් පරීක්ෂා කරයි.
- `TcpPuncher`: එකම ප්‍රාදේශීය පෝට් නැවත භාවිත කර TCP එකවේලා විවෘත කිරීම සහ සම්බන්ධතාව සත්‍යාපනය කරයි.

මේ සියල්ල `PunchStrategy` ක්‍රියාත්මක කරන අතර, `method`, `signal_range`, `initiate` සහ `respond` සපයයි; `PunchCoordinator` විසින් ඒවා කැඳවයි.

### `PunchHost` සහ `PunchSignal`

`PunchHost` I/O සහ කාලය අමූර්ත කරයි: බෆර් වෙන්කරගැනීම/විනිවිද දැමීම, UDP බැඳීම, පෝට් පොකුරක් බැඳීම, TCP එකවේලා විවෘත කිරීම, නිදි වීම, වත්මන් කාලය, පරාවර්තිත ලිපින සහ TTL සැකසුම්. සැබෑ ක්‍රියාත්මක කිරීම `mpath-hio` හි `HioPunchHost` සහ `ObfsPunchHost` හි දැක්වෙන අතර, අනුකරණ ක්‍රියාත්මක කිරීම `SimPunchHost` හි දැක්වේ.

`PunchSignal` විසින් `ControlMsg` යැවීම සහ භාරගැනීම පමණක් අවශ්‍ය වේ. `CtlPunchSignal` ඕනෑම `mpath_ctl::ControlChannel` එකක් සංඥා නාලිකාවක් ලෙස අනුවාදය කළ හැකිය.

### සම්බන්ධ crate

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT වර්ග සහ පියවර.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): පාලන පණිවිඩ සහ සංඥා නාලිකා.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): සබැඳි සහ ලිපින අමූර්තනය.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：සැබෑ socket පෝෂකය.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：නියතික පෝෂකය සහ NAT අනුකරණය.
