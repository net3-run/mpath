# রানটাইম-নিরপেক্ষ NAT হোল-পাঞ্চিং সমন্বয়

`mpath-punch` NAT পারাপারের পরে দুটি পথ খোলায় দায়িত্বশীল: উভয় পক্ষের NAT ধরন ও ক্যান্ডিডেট ঠিকানা আদান-আদান, সরাসরি/কন/সিমেট্রিক/রিলে স্ট্র্যাটেজি নির্বাচন, এবং সন্ধান সফল হওয়ার পরে সেশনে সরাসরি বুঝিয়ে দেওয়া যোগ্য লিংক হস্তান্তর; UDP প্রাপ্য না থাকলে TCP স্যিমুল্টেনিয়াস ওপেনেও সুইচ করা যায়।

`crate` নিজে সকেট ও ঘড়ির সাথে স্পর্শ করে না, সকল I/O `PunchHost`-এর মাধ্যমে এবং সকল সিগ্নালিং `PunchSignal`-এর মাধ্যমে ইনজেক্ট করা হয়, তাই একই স্ট্র্যাটেজি সেট আসল `hio` রানটাইমের [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ও নিরীক্ষামূলক সিমুলেটর [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) উভয়েই চলাতে পারে।

## ব্যবহার ও ইন্টারফেস

```rust
//! উভয় পক্ষের NAT ধরন অনুযায়ী হোল-পাঞ্চিং স্ট্র্যাটেজি নির্বাচন ও সন্ধান প্যাকেজ যাচাই প্রদর্শন।

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // কন NAT, প্রেডিকেটবল সিমেট্রিক NAT-এর ক্ষেত্রে সিমেট্রিক পক্ষের পোর্ট প্রেডিকশন ব্যবহার করে
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // সন্ধান প্যাকেজ নির্দিষ্ট ৩২ বাইট, magic ও CRC32 যাচাইসহ
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // প্রতিক্রিয়া পক্ষ নিজের nonce দিয়ে Pong প্রতিক্রিয়া দেয়
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

সম্পূর্ণ কোড দেখুন [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs)।

### স্ট্র্যাটেজি নির্বাচন

`select_punch_method(local, remote)` উভয় পক্ষের `NatType` কে `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) এ সম্বলিত করে, তারপর সিদ্ধান্ত টেবিল থেকে `PunchMethod` পাওয়া যায়:

- `Direct`: উভয় পক্ষই পাবলিক নেটওয়ার্কে, সরাসরি সংযোগ।
- `Cone`: যেকোনো এক পক্ষ খোলা অথবা উভয়ই কন।
- `SymToCone`: কন ও সিমেট্রিক কম্বিনেশন।
- `BothEasySym`: উভয় পক্ষই প্রেডিকেটবল স্ট্রাইডসহ সিমেট্রিক NAT।
- `TcpSimOpen`: কলার কর্তৃক UDP পথ প্রাপ্য না থাকলে আলাদাভাবে `TcpPuncher` নির্বাচিত হয়; সিদ্ধান্ত টেবিল এটি ফেরত দেয় না।
- `RelayOnly`: যেকোনো এক পক্ষ অজানা বা হার্ড সিমেট্রিক, শুধুমাত্র রিলেতে চলা যায়।

### `PunchProfile` ও ক্যান্ডিডেট ঠিকানা

`PunchProfile`-এ `nat`, প্রেডিকশন স্ট্রাইড `stride`, দ্বন্দ্ব নিরসনের `nonce`, এবং সর্বোচ্চ `MAX_CANDIDATE_CNT` টি `Candidate` থাকে। `Candidate` হলো `LinkAddr`, অগ্রাধিকার ও রিফ্লেক্টেড ঠিকানা কিনা। `Encode` / `Decode` ইমপ্লিমেন্ট করে, সরাসরি কন্ট্রোল মেসেজ পেলোয়ে রাখা যায়।

### `PunchPacket`

নির্দিষ্ট ৩২ বাইট সন্ধান প্যাকেজ, magic ও ভার্সনের পর ক্রমে `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`, শেষ ৪ বাইট CRC32।

- `ping(session_token, sender_nonce, seq)` সন্ধান তৈরি করে।
- `pong(local_nonce)` প্রতিক্রিয়া তৈরি করে।
- `encode_to(buf)` লেখে এবং দৈর্ঘ্য ফেরত দেয়।
- `decode_verify(pkt)` দৈর্ঘ্য, magic, ভার্সন ও CRC32 যাচাই করে।

### `PunchCoordinator`

একটি হোল-পাঞ্চিং চক্রের সম্পূর্ণ প্রক্রিয়া:

- `negotiate(signal, local, req_id)` `PunchProfile` আদান-আদান করে, `nonce`-এর আকার অনুযায়ী `GlareRole` নির্ধারণ করে, এবং দূরবর্তী profile, নির্বাচিত পদ্ধতি ও রোল ফেরত দেয়।
- `run_strategy(peer_key, role, ctx, strategy)` বিকোয়া, ব্ল্যাকলিস্ট ও সিমেট্রিক পাঞ্চিং এক্সক্লুসিভ লকের সুরক্ষায় স্ট্র্যাটেজি চালায়, `Vec<PunchedPath>` ফেরত দেয়।

`resolve_glare` হলো নিরীক্ষামূলক সমকালীন উদ্যোগের নিরসন। `PunchBackoff` ব্যর্থতার সংখ্যা অনুযায়ী সূচকীয় বিকোয়া করে, `PunchBlacklist` ধারাবাহিক ব্যর্থতার পর পরিক্রমণিকভাবে প্রতিকৃতিকে নিষিদ্ধ করে, `SymPunchLock` নিশ্চিত করে একই সময়ে শুধু একটি ভারী সিমেট্রিক পাঞ্চিং চলে।

### অন্তর্নিহিত স্ট্র্যাটেজি

- `ConePuncher`: ক্যান্ডিডেট ঠিকানা আদান-আদানের পর দ্বিমুখী সন্ধান প্রেরণ, কন NAT-এর জন্য উপযুক্ত।
- `SymPuncher`: `sym_to_cone()` কন-প্রতি-সিমেট্রিকের জন্য, `both_easy_sym()` উভয় প্রেডিকেটবল সিমেট্রিকের জন্য; অভ্যন্তরীণভাবে `PortSpray` দিয়ে প্রেডিক্টেড পোর্টের কাছাকাছি স্প্রে করে।
- `TcpPuncher`: একই লোকাল পোর্ট ব্যবহার করে TCP স্যিমুল্টেনিয়াস ওপেন ও সংযোগ যাচাই।

এগুলো সব `PunchStrategy` ইমপ্লিমেন্ট করে, `method`, `signal_range`, `initiate` ও `respond` প্রদান করে, `PunchCoordinator` কল করে।

### `PunchHost` ও `PunchSignal`

`PunchHost` I/O ও ঘড়ির নির্ধারণ করে: বফার অ্যালোকেট/রিলিজ, UDP বাইন্ড, পোর্ট পুল বাইন্ড, TCP স্যিমুল্টেনিয়াস ওপেন, স্লিপ, বর্তমান সময়, রিফ্লেক্টেড ঠিকানা ও TTL সেট। আসল ইমপ্লিমেন্ট `mpath-hio`-এর `HioPunchHost` ও `ObfsPunchHost`, সিমুলেশন ইমপ্লিমেন্ট `SimPunchHost`।

`PunchSignal` শুধুমাত্র `ControlMsg` প্রেরণ ও গ্রহণ চায়। `CtlPunchSignal` যেকোনো `mpath_ctl::ControlChannel` কে সিগ্নালিং চ্যানেলে অ্যাপট করতে পারে।

### সংশ্লিষ্ট crate

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT ধরন ও স্ট্রাইড।
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): কন্ট্রোল মেসেজ ও সিগ্নালিং চ্যানেল।
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): লিংক ও ঠিকানা নির্ধারণ।
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：আসল socket হোস্ট।
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：নির্ধারিত হোস্ট এবং NAT সিমুলেশন।
