# NAT আচরণের শ্রেণিবিন্যাস ও STUN এনকোডিং-ডিকোডিং

`mpath-nat` হলো I/O-বিহীন NAT নির্ণয় লাইব্রেরি: এটি STUN অনুসন্ধান থেকে পাওয়া ম্যাপিং ঠিকানাগুলোকে ৯ ধরনের NAT আচরণে সাজায় এবং পোর্ট অফসেটের ভিত্তিতে নির্ধারণ করে, সিমেট্রিক NAT-এর পোর্ট পূর্বানুমেয় কি না এবং সরাসরি হোল পাঙ্চার করা যায় কি না।

একই crate-এ RFC 5389 STUN বাইন্ডিং প্যাকেটের এনকোডিং-ডিকোডিং, NAT-PMP ও PCP পোর্ট-ম্যাপিং প্যাকেট বিশ্লেষণ, পাশাপাশি সমকালীন অনুসন্ধানে পুনঃব্যবহারযোগ্য EWMA ও হেজিং বিলম্ব গণনার সুবিধাও রয়েছে।

## ব্যবহার ও ইন্টারফেস

```rust
//! STUN বাইন্ডিং প্যাকেটের এনকোডিং-ডিকোডিং এবং NAT আচরণের শ্রেণিবিন্যাস প্রদর্শন।

use std::{error::Error, net::SocketAddr};

use mpath_nat::{NatClassifier, NatProbeInput, NatType, StunReq, StunResp};

fn main() -> Result<(), Box<dyn Error>> {
  let tx_id = [7u8; 12];
  let req = StunReq {
    tx_id,
    change_ip: true,
    change_port: false,
    add_fingerprint: true,
  };

  // অনুরোধ এনকোড করে পুনরায় পড়ে FINGERPRINT ও ফিল্ডগুলোর সামঞ্জস্য যাচাই করা হয়
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // ম্যাপিং ঠিকানাসহ প্রতিক্রিয়া তৈরি করে ডিকোড করা হয়
  let mapped: SocketAddr = "203.0.113.10:41000".parse()?;
  let resp = StunResp {
    tx_id,
    mapped: Some(mapped),
    other: None,
    add_fingerprint: true,
  };
  let rlen = resp.encode_to(&mut raw)?;
  let got = StunResp::decode_from(&raw[..rlen])?;
  assert_eq!(got.mapped, Some(mapped));

  // পর্যবেক্ষণের ফলাফল দিয়ে NAT আচরণ নির্ধারণ করা হয়: ম্যাপিং অপরিবর্তিত এবং IP/পোর্ট পরিবর্তনের কোনো প্রতিক্রিয়া পাওয়া যায়নি
  let report = NatClassifier::classify(&NatProbeInput {
    local_addr: Some("192.168.1.2:5000".parse()?),
    mapped_primary: Some(mapped),
    mapped_other: Some(mapped),
    ..Default::default()
  });
  println!("{:?} stride={}", report.nat, report.stride);
  assert_eq!(report.nat, NatType::PortRestricted);
  Ok(())
}
```

সম্পূর্ণ কোড দেখুন [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs)।

### `NatType`

RFC 5780 এবং পূর্বানুমেয় ধাপবিশিষ্ট সিমেট্রিক NAT-এর সঙ্গে সামঞ্জস্যপূর্ণ ৯টি মানের এনুম:

- `OpenInternet`: স্থানীয় পাবলিক ঠিকানা ও ম্যাপিং ঠিকানা একই।
- `NoPat`: পাবলিক IP রয়েছে, তবে পোর্ট 1:1 অনুপাতে পরিবর্তিত হয়।
- `FullCone`、`Restricted`、`PortRestricted`: এন্ডপয়েন্ট-নিরপেক্ষ ম্যাপিংয়ের কোন NAT; পার্থক্যটি ইনকামিং ফিল্টারিং শর্তে।
- `Symmetric`: ম্যাপিং পোর্ট গন্তব্য ঠিকানার সঙ্গে পরিবর্তিত হয়, অফসেট পূর্বানুমেয় নয়।
- `SymUdpFirewall`: শুধু ইতিমধ্যে আউটবাউন্ড রেকর্ড থাকা গন্তব্যকে অনুমতি দেয়, ম্যাপিং নিজে গন্তব্য অনুযায়ী পরিবর্তিত হয় না।
- `SymmetricEasyInc`、`SymmetricEasyDec`: পোর্ট একটি নির্দিষ্ট ধনাত্মক/ঋণাত্মক ধাপে বৃদ্ধি পায়, পূর্বানুমেয় এবং পোর্ট স্প্রেয়িংয়ে ব্যবহারযোগ্য।

নির্ণয়ে সহায়ক: `is_open`、`is_cone`、`is_easy_sym`、`is_symmetric`। সিরিয়ালাইজেশনের জন্য `as_u8` / `from_u8`, এবং `Encode` / `Decode` বাস্তবায়ন রয়েছে।

### `NatClassifier`

`NatProbeInput` একটি অনুসন্ধানের সমস্ত আদি পর্যবেক্ষণ গ্রহণ করে:

- `local_addr`: স্থানীয় বাইন্ডিং ঠিকানা।
- `mapped_primary`: প্রধান STUN এন্ডপয়েন্ট থেকে প্রতিবেদিত বাহ্যিক ঠিকানা।
- `mapped_other`: একই স্থানীয় socket থেকে দ্বিতীয় STUN এন্ডপয়েন্টে অনুরোধ করে পাওয়া ম্যাপিং।
- `mapped_stun_li`: অনুসন্ধানের ক্রম অনুযায়ী রেকর্ড করা একাধিক স্বতন্ত্র STUN ম্যাপিং।
- `recv_change_ip_port`、`recv_change_port`: RFC 5780-এর IP পরিবর্তন/পোর্ট পরিবর্তনের প্রতিক্রিয়া প্যাকেট পৌঁছেছে কি না।
- `port_sample_li`: একাধিক ক্রমিক বাইন্ডিং থেকে পাওয়া ম্যাপিং পোর্ট, যা ধাপের মান অনুমান করতে ব্যবহৃত হয়।

`NatClassifier::classify(&input)` `NatReport { nat, mapped, stride }` ফেরত দেয়। `stride` হলো অনুমানকৃত পোর্ট ধাপ; অনুমান করা সম্ভব না হলে এর মান 0।

### STUN প্যাকেট

`StunReq` একটি Binding Request নির্দেশ করে; এর ফিল্ড হলো ১২ বাইটের `tx_id`、`change_ip`、`change_port` এবং `add_fingerprint`। `encode_to(&mut buf)` প্যাকেটে লিখে দৈর্ঘ্য ফেরত দেয়, আর `decode_from(pkt)` magic cookie ও FINGERPRINT যাচাই করে। `StunResp`-এ `mapped` ও `other`—দুটি ঐচ্ছিক এন্ডপয়েন্ট থাকে; এর এনকোডিং-ডিকোডিং ইন্টারফেসও একই।

### পোর্ট-ম্যাপিং

- `MapRequest` + `MapProtocol`: `encode_natpmp` NAT-PMP অনুরোধ তৈরি করে, আর `encode_pcp` PCP অনুরোধ তৈরি করে।
- `decode_natpmp_map` / `decode_pcp_map`: প্রতিক্রিয়া বিশ্লেষণ করে `MapLease` বা `PcpMapResponse` পাওয়া যায়।
- `renew_after_sec`: লিজের মেয়াদ অনুযায়ী নবায়নের সময় নির্ধারণ করে।

### বিলম্ব অনুমান

`EwmaRtt`-এ `record_ok(rtt_us)` সফল নমুনাগুলো সংকুচিত করে (alpha 1/4), `record_fail(now_ns)` সূচকীয়ভাবে বিলম্ব বাড়িয়ে কুলডাউনে প্রবেশ করায়, আর `in_cooldown` জানায় এখনো কুলডাউন অবস্থায় আছে কি না।

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` RTT-এর p75 মান 1.5 দিয়ে গুণ করে এবং নির্ধারিত পরিসরের মধ্যে সীমাবদ্ধ রাখে; এটি সমকালীন অনুরোধের হেজিং বিলম্ব হিসেবে ব্যবহৃত হয়। কোনো নমুনা না থাকলে `fallback` ফেরত দেয়।

### সম্পর্কিত crate

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): বাইনারি পড়া-লেখা এবং `Encode` / `Decode`।
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): শ্রেণিবিন্যাসের ফলাফল ব্যবহার করে হোল পাঙ্চারের কৌশল নির্বাচন করে।
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): ৯-অবস্থার NAT গেটওয়ে সিমুলেট করে।
