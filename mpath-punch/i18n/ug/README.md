# ئىجرا ۋاقتى بىلەن مۇناسىۋەتسىز NAT تېشىپ ئۆتۈش ماسلاشتۇرۇشى

`mpath-punch` NAT ئارقىسىدىكى ئىككى يولنى تېشىپ ئۆتۈشكە مەسئۇل: ئىككى تەرەپنىڭ NAT تىپى ۋە نامزات ئادرېسلىرىنى ئالماشتۇرۇپ، بىۋاسىتە ئۇلىنىش، قۇيۇقشەكىللىك، سىممېترىك ياكى ۋاسىتىلىك سىياسەتنى تاللايدۇ؛ سىناق مۇۋەپپەقىيەتلىك بولغاندىن كېيىن بىۋاسىتە سېسسىيەگە بېرىشكە بولىدىغان باغلىنىشنى تاپشۇرىدۇ؛ UDP ئىشلىتىشكە بولمىغاندا، TCP نىمۇ بىرلا ۋاقىتتا ئېچىشقا بولىدۇ.

crate نىڭ ئۆزى socket ۋە سائەتكە تەگكۈزمەيدۇ؛ بارلىق I/O `PunchHost` ئارقىلىق، بارلىق سىگناللار بولسا `PunchSignal` ئارقىلىق كىرگۈزۈلىدۇ. شۇڭا ئوخشاش سىياسەتنى ھەقىقىي `hio` مۇھىتىدىكى [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) دا، ياكى بەلگىلىكلىك تەقلىدلىگۈچ [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) دا ئىجرا قىلىشقا بولىدۇ.

## ئىشلىتىش ۋە ئارايۈز

```rust
//! ئىككى تەرەپنىڭ NAT تىپىغا قاراپ تېشىپ ئۆتۈش سىياسىتىنى تاللاش ۋە تېشىپ ئۆتۈش سىناق خەۋەرلىرىنى تەكشۈرۈشنى كۆرسىتىدۇ.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // قۇيۇقشەكىللىك NAT مۆلچەرلىگىلى بولىدىغان سىممېترىك NAT غا سىممېترىك تەرەپ پورتى مۆلچەرلىنىشىنى ئىشلىتىدۇ
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // سىناق خەۋىرى مۇقىم 32 بايت بولۇپ، magic ۋە CRC32 تەكشۈرۈشىنى ئۆز ئىچىگە ئالىدۇ
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // قارشى تەرەپ ئۆزىنىڭ nonce سى بىلەن Pong قايتۇرىدۇ
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

تولۇق كودنى [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs) دىن كۆرۈڭ.

### سىياسەت تاللاش

`select_punch_method(local, remote)` ئىككى تەرەپنىڭ `NatType` سىنى `UdpNatClass` غا (`Open`، `Cone`، `EasySym`، `HardSym`، `Unknown`) خۇلاسىلەيدۇ، ئاندىن قارار جەدۋىلىدىن `PunchMethod` نى تاپىدۇ:

- `Direct`: ئىككى تەرەپمۇ ئاممىۋى توردا بولسا، بىۋاسىتە ئۇلىنىدۇ.
- `Cone`: تەرەپلەرنىڭ بىرى ئوچۇق ياكى ھەر ئىككىسى قۇيۇقشەكىللىك بولسا.
- `SymToCone`: قۇيۇقشەكىللىك بىلەن سىممېترىك تىپنىڭ بىرلەشمىسى.
- `BothEasySym`: ھەر ئىككى تەرەپ مۆلچەرلىگىلى بولىدىغان قەدەم ئۇزۇنلۇقىغا ئىگە سىممېترىك NAT بولسا.
- `TcpSimOpen`: UDP يولى ئىشلىتىشكە بولمىغاندا چاقىرغۇچى تەرەپ ئايرىم `TcpPuncher` نى تاللايدۇ؛ قارار جەدۋىلى بۇنى قايتۇرمايدۇ.
- `RelayOnly`: تەرەپلەرنىڭ بىرى نامەلۇم ياكى قاتتىق سىممېترىك بولسا، پەقەت ۋاسىتىلىك يول ئارقىلىق ئۆتۈشكە بولىدۇ.

### `PunchProfile` ۋە نامزات ئادرېسلار

`PunchProfile` `nat`، مۆلچەر قەدەم ئۇزۇنلۇقى `stride`، توقۇنۇشنى ھەل قىلىشقا ئىشلىتىلىدىغان `nonce` ۋە ئەڭ كۆپ بولغاندا `MAX_CANDIDATE_CNT` دانە `Candidate` نى ئۆز ئىچىگە ئالىدۇ. `Candidate` `LinkAddr`، ئالدىنقى قاتار دەرىجىسى ۋە قايتۇرما ئادرېس ئىكەنلىكىدىن تەركىب تاپىدۇ. `Encode` / `Decode` نى ئەمەلگە ئاشۇرغانلىقتىن، ئۇنى كونترول خەۋىرىنىڭ يۈكىگە بىۋاسىتە قويغىلى بولىدۇ.

### `PunchPacket`

مۇقىم 32 بايتلىق سىناق خەۋىرىدە magic ۋە نەشرىدىن كېيىن ئۇدا `kind` (`Ping` / `Pong`)، `flag`، `session_token`، `sender_nonce`، `seq` كېلىدۇ؛ ئاخىرقى 4 بايت CRC32 بولىدۇ.

- `ping(session_token, sender_nonce, seq)` سىناق خەۋىرى ھاسىل قىلىدۇ.
- `pong(local_nonce)` جاۋاب ھاسىل قىلىدۇ.
- `encode_to(buf)` سانلىق مەلۇماتقا يېزىپ، ئۇزۇنلۇقىنى قايتۇرىدۇ.
- `decode_verify(pkt)` ئۇزۇنلۇق، magic، نەشر ۋە CRC32 نى تەكشۈرىدۇ.

### `PunchCoordinator`

بىر قېتىملىق تېشىپ ئۆتۈش ماسلاشتۇرۇشىنىڭ تولۇق جەريانى:

- `negotiate(signal, local, req_id)` `PunchProfile` لارنى ئالماشتۇرۇپ، `nonce` نىڭ چوڭ-كىچىكلىكىگە قاراپ `GlareRole` نى بەلگىلەيدۇ، ۋە يىراق تەرەپنىڭ profile، تاللانغان ئۇسۇل ۋە رولىنى قايتۇرىدۇ.
- `run_strategy(peer_key, role, ctx, strategy)` قايتىش، قارا تىزىم ۋە سىممېترىك تېشىپ ئۆتۈشنىڭ ئۆزئارا قۇلۇپلىنىشى قوغدىمىدا سىياسەتنى ئىجرا قىلىپ، `Vec<PunchedPath>` قايتۇرىدۇ.

`resolve_glare` بەلگىلىك ھالدا ھەر ئىككى تەرەپنىڭ قارار چىقىرىشىنى بىرلا ۋاقىتتا باشلايدۇ. `PunchBackoff` مەغلۇبىيەت قېتىم سانىغا ئاساسەن كۆپەيتكىچلىك قايتىشنى ئىجرا قىلىدۇ؛ `PunchBlacklist` ئۇدا مەغلۇب بولغاندىن كېيىن قارشى تەرەپنى ۋاقىتلىق توسۇيدۇ؛ `SymPunchLock` بولسا بىر ۋاقىتتا پەقەت بىرلا ئېغىر سىممېترىك تېشىپ ئۆتۈشنىڭ ئىجرا قىلىنىشىغا كاپالەتلىك قىلىدۇ.

### ئىچكى سىياسەتلەر

- `ConePuncher`: نامزات ئادرېسلارنى ئالماشتۇرغاندىن كېيىن ھەر ئىككى تەرەپكە سىناق خەۋىرى يوللايدۇ؛ قۇيۇقشەكىللىك NAT قا ماس كېلىدۇ.
- `SymPuncher`: `sym_to_cone()` قۇيۇقشەكىللىك بىلەن سىممېترىك تىپنىڭ بىرلەشمىسىگە، `both_easy_sym()` ھەر ئىككى تەرەپ مۆلچەرلىگىلى بولىدىغان سىممېترىك NAT قا ئىشلىتىلىدۇ؛ ئىچىدە `PortSpray` ئارقىلىق مۆلچەرلەنگەن پورت ئەتراپىغا پورت سېپىلىدۇ.
- `TcpPuncher`: ئوخشاش يەرلىك پورتنى قايتا ئىشلىتىپ TCP نى بىرلا ۋاقىتتا ئېچىدۇ ۋە ئۇلىنىشنى تەكشۈرىدۇ.

ئۇلارنىڭ ھەممىسى `PunchStrategy` نى ئەمەلگە ئاشۇرۇپ، `method`، `signal_range`، `initiate` ۋە `respond` نى تەمىنلەيدۇ؛ بۇلارنى `PunchCoordinator` چاقىرىدۇ.

### `PunchHost` ۋە `PunchSignal`

`PunchHost` I/O ۋە سائەتنى ئابستراكتلاشتۇرىدۇ: بوفېر تەقسىملەش/قايتۇرۇش، UDP باغلاش، پورت توپى باغلاش، TCP نى بىرلا ۋاقىتتا ئېچىش، ئۇيقۇغا كېتىش، ھازىرقى ۋاقىت، قايتۇرما ئادرېس ۋە TTL تەڭشىمىنى باشقۇرىدۇ. ھەقىقىي ئەمەلگە ئاشۇرۇش `mpath-hio` دىكى `HioPunchHost` ۋە `ObfsPunchHost` دا، تەقلىدىي ئەمەلگە ئاشۇرۇش `SimPunchHost` دا كۆرسىتىلگەن.

`PunchSignal` پەقەت `ControlMsg` نى يوللاش ۋە قوبۇل قىلىشنى تەلەپ قىلىدۇ. `CtlPunchSignal` ھەر قانداق `mpath_ctl::ControlChannel` نى سىگنال ئارىلىقىغا ماسلاشتۇرالايدۇ.

### مۇناسىۋەتلىك crate لار

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT تىپى ۋە قەدەم ئۇزۇنلۇقى.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): كونترول خەۋەرلىرى ۋە سىگنال ئارىلىقى.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): باغلىنىش ۋە ئادرېس ئابستراكتلىرى.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：ھەقىقىي socket يايغۇرى.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：قەتئىي يايغۇر ۋە NAT سىمۇلياتسىيەسى.
