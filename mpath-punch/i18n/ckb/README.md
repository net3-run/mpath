# هەماهەنگکردنی NAT Punch کە سەربەخۆی کاتی جێبەجێکردنە

`mpath-punch` بەرپرسیارە لە کردنەوەی دوو ڕێڕەو لە دوای NAT: ئاڵوگۆڕی جۆری NAT و ناونیشانی کاندیدی هەردوو لایەن، هەڵبژاردنی سیاسەتی ڕاستەوخۆ، Cone، Sym یان ڕێکار، و دوای سەرکەوتنی تاقیکردنەوە لینکێک دەگەڕێنێتەوە کە ڕاستەوخۆ بۆ session بە

ئەم crate نەخۆی socket و کات بەکارناوێت، هەموو I/O بە `PunchHost` ڕوودەدات و هەموو سیگنالینگ بە `PunchSignal` تێگیراون، بۆیە هەمان سیستەمی پەیکردن لە `hio` ڕەسەنی [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) یان لە سیمولەتۆری دیاریکراوی [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) دا بەکاردێت.

## بەکارهێنان و نەخشە

```rust
//! نموونەی هەڵبژاردنی سیستەمی پەیکردن بەپێی جۆری NAT ی هەردوولا و دڵنیابوونەوەی پەیامی پەیکردن.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // NAT ی ئەسکۆنێ بۆ NAT ی سیمەتریک کە پێشبینیکراو، بە پێشبینیکردنی پۆرت تەنیای سیمەتریک
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // پەکێتی ڤۆشینی ستانداردی 32 بایتە، لەگەڵ magic و CRC32
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // لایەنی دۆڕاو Pong بە nonceی خۆی وەڵام دەداتەوە
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

بۆ کۆدی تەواو سەیری [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs) بکە.

### هەڵبژاردنی ڕێبەری

`select_punch_method(local, remote)` `NatType`ی هەردوولا کێڵوەوە دەبێت بۆ `UdpNatClass` (`Open`، `Cone`، `EasySym`، `HardSym`، `Unknown`)، پاشان لە ڕووکاری بڕیاردانەوە `PunchMethod` وەردەگرێت:

- `Direct`：هەردوولا لە تۆڕی گشتیدا دان، ڕاستەوخۆ پەیوەندیان پێک دەهێنێت.
- `Cone`：ئەگەر یەکێک لە لایەکان کراوە بێت یان هەردوولا cone بن.
- `SymToCone`：کۆبوندنی cone و symmetric.
- `BothEasySym`：هەردوولا symmetric NATن بە strideی پێشبینیکراو.
- `TcpSimOpen`：caller ئەگەر ڕێڕەوی UDP بەردەست نەبێت `TcpPuncher` بەجیا هەڵدەبژێرێت، ڕووکاری بڕیاردانەوە نایدەگەڕێنێتەوە.
- `RelayOnly`：ئەگەر یەکێک لە لایەکان نامەزانی بن یان HardSym بن، تەنها relay بەکاردێت.

### `PunchProfile` و ناونیشانە هەڵبژێردراوەکان

`PunchProfile` `nat`، strideی پێشبینیکراو `stride`، `nonce` بۆ ئاسانکردنی ڕووبەڕووبوونەوە، و نزیکەی `MAX_CANDIDATE_CNT` دانە `Candidate` لەخۆدەگرێت. `Candidate` لە `LinkAddr`، priority و ئەوەی ئایا ناونیشانی reflexiveیە یان نە، پێکدێت. `Encode` / `Decode` جێبەجێ دەکات و دەتوانرێت ڕاستەوخۆ لە پۆلی control message بێت.

### `PunchPacket`

پەکێتی ڤۆشینی ستانداردی 32 بایتە، دوای magic و version بەردۆز `kind` (`Ping` / `Pong`)، `flag`، `session_token`، `sender_nonce`، `seq`، و 4 بایتی کۆتایی CRC32ـن.

- `ping(session_token, sender_nonce, seq)` probe دروست دەکات.
- `pong(local_nonce)` وەڵام دروست دەکات.
- `encode_to(buf)` نووسدەتەوە و درێژی دەگەڕێنێتەوە.
- `decode_verify(pkt)` درێژی، magic، version و CRC32 دڵنیا دەکاتەوە.

### `PunchCoordinator`

پرۆسەی تەواوی ڕێکخستنی یەک جار hole punch:

- `negotiate(signal, local, req_id)` `PunchProfile` دەگۆڕێتەوە، بەپێی قەبارەی `nonce` `GlareRole` وەردەگرێت، و profileی لایەنی دۆڕاو، ڕێبەری هەڵبژێردراو و ڕۆڵ دەگەڕێنێتەوە.
- `run_strategy(peer_key, role, ctx, strategy)` ڕێبەری جێبەجێ دەکات لە ژێر پاراستی backoff، blacklist و mutexی symmetric punch، و `Vec<PunchedPath>` دەگەڕێنێتەوە.

`resolve_glare` بڕیاری ڕاستەوخۆی هەوڵی هاوئاراستایە. `PunchBackoff` بەپێی ژمارەی شکست backoffی ئەکسپۆنێسیاڵی هەیە، `PunchBlacklist` دوای شکستە بەرەوڕەوەکان لایەنی دۆڕاو بۆ کاتێک ڕادەگرێت، `SymPunchLock` دڵنیای دەکاتەوە کە لە هەر کاتێکدا تەنها یەک punchی symmetricی قوڵ کار بکات.

### ڕێبەرە ناوخۆییەکان

- `ConePuncher`：دوای گۆڕینەوەی ناونیشانە هەڵبژێردراوەکان probe لە هەردوو ئاراستە دەنێرێت، بۆ cone NAT گونجاوە.
- `SymPuncher`：`sym_to_cone()` بۆ cone بەرامبەر symmetric، `both_easy_sym()` بۆ هەردوولا symmetricی پێشبینیکراو؛ ناوەوە `PortSpray` بەکاردەهێنێت بۆ بڵاوکردنەوە لە دەوری پۆرتە پێشبینیکراوەکان.
- `TcpPuncher`：هەمان پۆرتی ناوخۆیی دوبارە بەکاردەهێنێت بۆ TCP simultaneous open و دڵنیاکردنەوەی پەیوەندی.

هەموویان `PunchStrategy` جێبەجێ دەکەن، `method`، `signal_range`، `initiate` و `respond` پێشکەش دەکەن، و لەلایەن `PunchCoordinator`ەوە بانک دەکرێن.

### `PunchHost` و `PunchSignal`

`PunchHost` I/O و کات بە شێوەی abstract دەکات: دابەشکردن/دەستبەسەرگرتنەوەی buffer، گەڕانەوەی UDP، گەڕانەوەی ڕیزپۆرت، TCP simultaneous open، خەو، کاتی ئێستا، ناونیشانی reflexive و ڕێکخستنی TTL. جێبەجێکردنی ڕاستەقینە لە `HioPunchHost` و `ObfsPunchHost`ی `mpath-hio`دایە، و جێبەجێکردنی simulated لە `SimPunchHost`دایە.

`PunchSignal` تەنها ناردن و وەرگرتنی `ControlMsg` داوا دەکات. `CtlPunchSignal` دەتوانێت هەر `mpath_ctl::ControlChannel`ێک بگۆڕێت بۆ ڕێڕەوی سیگناڵ.

### crateی پەیوەست

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): جۆری NAT و stride.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): ڕایدەستەی کۆنترۆڵ و ڕێڕەوی سیگناڵ.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstractی link و ناونیشان.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：هاوستی سۆکێتی ڕاستەقینە.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：هاوستی دیاریکراو و هاوشێوەسازی NAT.
