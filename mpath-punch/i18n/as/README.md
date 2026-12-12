# ৰাণটাইম-নিৰপেক্ষ NAT হ'ল পঞ্চিং সমন্বয়

`mpath-punch`-এ NAT-ৰ পাছত দুখন পাথ খুলি থোৱাৰ দায়িত্ব লয়: দুয়োপক্ষৰ NAT প্ৰকাৰ আৰু বিকল্প ঠিকনাৰ বিনিময় কৰা, প্ৰত্যক্ষ সংযোগ, ক'ন, সমমিত্ৰ বা ৰিলে' নীতি বাছনি কৰা, আৰু সন্ধান সফল হ'লে সংঘটনক প্ৰত্যক্ষভাৱে দিব পৰা লিংক প্ৰদান কৰা; UDP উপলব্ধ নথাকাকালীনলৈ TCP-ৰ সময়ত খোলা ব্যৱহাৰ কৰিব পাৰি।

crate-টোৱে নিজে socket আৰু ক্লকৰ সৈতে সম্পৰ্ক নাই, সকলো I/O `PunchHost`-ৰ জৰিয়তে আৰু সকলো সিগ্নেলিং `PunchSignal`-ৰ জৰিয়তে নিৰ্দেশিত, সেয়েতে একেই নীতিৰ সেট প্ৰকৃত `hio` ৰাণটাইমৰ [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ত চলাব পাৰি, আৰু নিৰ্ণায়ক চিমুলেটৰ [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) ত চলাব পাৰি।

## ব্যৱহাৰ আৰু ইণ্টাফেছ

```rust
//! দুয়োপক্ষৰ NAT প্ৰকাৰ অনুসৰি হ'ল পঞ্চিং নীতি বাছনি কৰাৰ প্ৰদৰ্শন, আৰু হ'ল পঞ্চিং সন্ধান পেকেট পৰীক্ষা কৰা।

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // ক'ন NAT-এ পূৰ্বানুমানযোগ্য সমমিত্ৰ NAT-ৰ বিপক্ষে সমমিত্ৰ পক্ষৰ পৰ্ট পূৰ্বানুমান ব্যৱহাৰ কৰে
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // সন্ধান পেকেট স্থিৰ 32 বাইট, magic আৰু CRC32 পৰীক্ষাসহ
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // বিপক্ষ নিজৰ nonce-ৰে Pong উত্তৰ পঠায়
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

সম্পূৰ্ণ ক'ড [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs) ত চাওক।

### নীতি বাছনি

`select_punch_method(local, remote)`-এ দুয়োপক্ষৰ `NatType`-ক `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) লৈ সংকোচ কৰে, তাৰ পিছত সিদ্ধান্ত তালিকাত চাই `PunchMethod` পোৱা যায়:

- `Direct`: দুয়োপক্ষ পাব্লিক নেটৱৰ্কত আছে, প্ৰত্যক্ষভাৱে সংযোগ।
- `Cone`: যিকোনো এক পক্ষ `Open` বা দুয়োপক্ষ ক'ন।
- `SymToCone`: ক'ন আৰু সমমিত্ৰৰ সংমিশ্ৰণ।
- `BothEasySym`: দুয়োপক্ষ পূৰ্বানুমানযোগ্য স্ট্ৰাইড-ৰ সৈতে সমমিত্ৰ NAT।
- `TcpSimOpen`: গ্ৰাহকে UDP পাথ উপলব্ধ নথাকাকালীনলৈ `TcpPuncher` পৃথকভাৱে বাছনি কৰে, সিদ্ধান্ত তালিকাই ইয়াৰ পুনৰ্নিৰ্গতি নকৰে।
- `RelayOnly`: যিকোনো এক পক্ষ অজ্ঞাত বা কঠিন সমমিত্ৰ, মাতৃ ৰিলে' দৰ্কাই চলাব পাৰি।

### `PunchProfile` আৰু বিকল্প ঠিকনা

`PunchProfile`-ত `nat`, পূৰ্বানুমান স্ট্ৰাইড `stride`, সংঘাত সিদ্ধান্তৰ বাবে `nonce`, আৰু সৰ্বাধিক `MAX_CANDIDATE_CNT` টা `Candidate` থাকে। `Candidate`-ত `LinkAddr`, প্ৰাযোজিতা আৰু প্ৰতিফলিত ঠিকনা নে নহয়, এইবোৰ থাকে। `Encode` / `Decode` স্থাপন কৰি, প্ৰত্যক্ষভাৱে নিয়ন্ত্ৰণ বাৰ্তাৰ পেলোডত ৰখা যাব।

### `PunchPacket`

স্থিৰ 32 বাইট সন্ধান পেকেট, magic আৰু সংস্কৰণৰ পিছত ক্ৰমে `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`, শেষত 4 বাইট CRC32।

- `ping(session_token, sender_nonce, seq)`-এ সন্ধান উৎপন্ন কৰে।
- `pong(local_nonce)`-এ উত্তৰ উৎপন্ন কৰে।
- `encode_to(buf)`-এ লিখি দৈৰ্ঘ্য ঘূৰাই আনে।
- `decode_verify(pkt)`-এ দৈৰ্ঘ্য, magic, সংস্কৰণ আৰু CRC32 পৰীক্ষা কৰে।

### `PunchCoordinator`

এবাৰ হ'ল পঞ্চিংৰ সম্পূৰ্ণ সমন্বয় প্ৰক্ৰিয়া:

- `negotiate(signal, local, req_id)`-এ `PunchProfile` বিনিময় কৰে, `nonce`-ৰ পৰিমাণ অনুসৰি `GlareRole` পোৱা যায়, আৰু দূৰৱৰ্তী profile, বাছনি কৰা নীতি আৰু ভূমিকা ঘূৰাই আনে।
- `run_strategy(peer_key, role, ctx, strategy)`-এ বিমূখ, ব্লেকলিষ্ট আৰু সমমিত্ৰ হ'ল পঞ্চিংৰ পারস্পৰিক বন্দীৰ ৰক্ষাত নীতি চলাই, `Vec<PunchedPath>` ঘূৰাই আনে।

`resolve_glare` নিৰ্ণায়ক সমযুক্ত প্ৰাৰম্ভৰ সিদ্ধান্ত। `PunchBackoff`-এ ব্যৰ্থতাৰ সংখ্যাৰ অনুপাতে সূচকীয় বিমূখ কৰে, `PunchBlacklist`-এ ধাৰাবাহিক ব্যৰ্থতাৰ পিছত বিপক্ষক সাময়িকভাৱে নিষিদ্ধ কৰে, আৰু `SymPunchLock` নিশ্চিত কৰে একেই সময়ে মাতৃ এটা গুৰুতৰ সমমিত্ৰ হ'ল পঞ্চিং চলে।

### অন্তৰ্নিহিত নীতি

- `ConePuncher`: বিকল্প ঠিকনাৰ বিনিময়ৰ পিছত দ্বি-দিশিক সন্ধান প্ৰেৰণ কৰে, ক'ন NAT-ৰ বাবে উপযুক্ত।
- `SymPuncher`: `sym_to_cone()` ক'নৰ বিপক্ষে সমমিত্ৰৰ বাবে, `both_easy_sym()` দুয়োপক্ষৰ পূৰ্বানুমানযোগ্য সমমিত্ৰৰ বাবে; আনুষ্ঠানিকভাৱে `PortSpray`-ৰে পূৰ্বানুমান পৰ্টৰ ওচৰত স্প্ৰে কৰে।
- `TcpPuncher`: একেই স্থানীয় পৰ্ট পুনৰ ব্যৱহাৰ কৰি TCP সময়ত খোলা আৰু সংযোগ পৰীক্ষা কৰে।

সকলোই `PunchStrategy` স্থাপন কৰে, `method`, `signal_range`, `initiate` আৰু `respond` প্ৰদান কৰে, `PunchCoordinator`-এ আহ্বান কৰে।

### `PunchHost` আৰু `PunchSignal`

`PunchHost`-এ I/O আৰু ক্লকৰ স্থূলীকৰণ কৰে: বাফাৰৰ প্ৰদান/উদ্ধাৰ, UDP-ৰ সংযোজন, পৰ্ট পুলৰ সংযোজন, TCP সময়ত খোলা, নিদ্ৰা, সৰ্ববৰ্তমান সময়, প্ৰতিফলিত ঠিকনা আৰু TTL নিৰ্দেশনা। প্ৰকৃত স্থাপন `mpath-hio`-ৰ `HioPunchHost` আৰু `ObfsPunchHost`-ত, চিমুলেশ্বন স্থাপন `SimPunchHost`-ত চাওক।

`PunchSignal`-এ মাতৃ `ControlMsg` প্ৰেৰণ আৰু গ্ৰহণৰ প্ৰয়োজন। `CtlPunchSignal`-এ যিকোনো `mpath_ctl::ControlChannel`-ক সিগ্নেলিং চেনেললৈ নিৰ্দিষ্ট কৰিব পাৰি।

### সংক্ৰাণ্ত crate

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT প্ৰকাৰ আৰু স্ট্ৰাইড।
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): নিয়ন্ত্ৰণ বাৰ্তা আৰু সিগ্নেলিং চেনেল।
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): লিংক আৰু ঠিকনাৰ স্থূলীকৰণ।
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：বাস্তৱ socket হোষ্ট।
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：নিৰ্ধাৰিত হোষ্ট আৰু NAT অনুকৰণ।
