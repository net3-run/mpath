# NAT আচৰণৰ শ্ৰেণীবিভাজন আৰু STUN এনকোডিং-ডিকোডিং

`mpath-nat` হৈছে I/O-বিহীন NAT নিৰ্ণয় লাইব্ৰেৰী: STUN অন্বেষণৰ পৰা পোৱা মেপিং ঠিকনাসমূহক 9 প্ৰকাৰৰ NAT আচৰণত সজায়, আৰু প’ৰ্ট অফছেটৰ ভিত্তিত সিমেট্ৰিক NAT পূৰ্বানুমানযোগ্য নে, পোনপটীয়াকৈ প’ৰ্ট-মেপিং কৰিব পাৰি নে নাই সেয়া নিৰ্ণয় কৰে।

একে crate-এ RFC 5389 STUN বাইণ্ডিং পেকেটৰ এনকোডিং-ডিকোডিং, NAT-PMP আৰু PCP প’ৰ্ট-মেপিং পেকেটৰ বিশ্লেষণ, লগতে সমকালীন অন্বেষণত পুনৰ ব্যৱহাৰযোগ্য EWMA আৰু হেজিং-ডিলে গণনাও প্ৰদান কৰে।

## ব্যৱহাৰ আৰু ইণ্টাৰফেচ

```rust
//! STUN বাইণ্ডিং পেকেটৰ এনকোডিং-ডিকোডিং আৰু NAT আচৰণৰ শ্ৰেণীবিভাজনৰ প্ৰদৰ্শন।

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

  // অনুৰোধ এনকোড কৰি পুনৰ পঢ়ি FINGERPRINT আৰু ফিল্ডসমূহৰ সামঞ্জস্য যাচাই কৰা
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // মেপিং ঠিকনাসহ প্ৰতিক্ৰিয়া নিৰ্মাণ কৰি ডিকোড কৰা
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

  // পৰ্যবেক্ষণৰ ফলাফলৰ ভিত্তিত NAT আচৰণ নিৰ্ণয় কৰা: মেপিং অপৰিৱৰ্তিত আৰু IP/প’ৰ্ট সলনিৰ প্ৰতিক্ৰিয়া পোৱা নগৈছে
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

সম্পূৰ্ণ ক’ড [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs)-ত আছে।

### `NatType`

RFC 5780 আৰু পূৰ্বানুমানযোগ্য পদক্ষেপ-দৈৰ্ঘ্যৰ সিমেট্ৰিক NATৰ সৈতে সামঞ্জস্যপূৰ্ণ 9টা মানৰ এনুম:

- `OpenInternet`: স্থানীয় পাব্লিক ঠিকনা আৰু মেপিং ঠিকনা একে।
- `NoPat`: পাব্লিক IP, কিন্তু প’ৰ্ট 1:1 অনুপাতত পৰিৱৰ্তিত।
- `FullCone`, `Restricted`, `PortRestricted`: এণ্ডপইণ্ট-নিৰপেক্ষ মেপিংযুক্ত ক’ন NAT; পাৰ্থক্যটো ইনবাউণ্ড ফিল্টাৰিংৰ চৰ্তত।
- `Symmetric`: মেপিং প’ৰ্ট লক্ষ্য ঠিকনা অনুসৰি সলনি হয় আৰু অফছেট পূৰ্বানুমানযোগ্য নহয়।
- `SymUdpFirewall`: কেৱল ইতিমধ্যে আউটবাউণ্ড ৰেকৰ্ড থকা লক্ষ্যৰ পেকেট অনুমোদন কৰে; মেপিং নিজে লক্ষ্য অনুসৰি সলনি নহয়।
- `SymmetricEasyInc`, `SymmetricEasyDec`: প’ৰ্ট এটা নিৰ্দিষ্ট ধনাত্মক/ঋণাত্মক পদক্ষেপেৰে বৃদ্ধি পায়; পূৰ্বানুমানযোগ্য হোৱা বাবে প’ৰ্ট স্প্ৰেই কৰিব পাৰি।

নিৰ্ণয় সহায়ক ফাংচন: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`। ছিৰিয়ালাইজেচনৰ বাবে `as_u8` / `from_u8`, ইমপ্লিমেণ্ট `Encode` / `Decode`।

### `NatClassifier`

`NatProbeInput`-এ এটা অন্বেষণৰ সকলো আদি পৰ্যবেক্ষণ গ্ৰহণ কৰে:

- `local_addr`: স্থানীয় বাইণ্ডিং ঠিকনা।
- `mapped_primary`: মুখ্য STUN এণ্ডপইণ্টে প্ৰকাশ কৰা বাহ্যিক ঠিকনা।
- `mapped_other`: একে স্থানীয় socket-এ দ্বিতীয় STUN এণ্ডপইণ্টলৈ অনুৰোধ কৰি পোৱা মেপিং।
- `mapped_stun_li`: অনুসন্ধানৰ ক্ৰম অনুসৰি নথিভুক্ত কৰা একাধিক স্বতন্ত্ৰ STUN মেপিং।
- `recv_change_ip_port`, `recv_change_port`: RFC 5780-ৰ IP সলনি/প’ৰ্ট সলনিৰ প্ৰতিক্ৰিয়া পেকেট উপস্থিত হৈছিল নে নাই।
- `port_sample_li`: একাধিক ক্ৰমবদ্ধ বাইণ্ডিংৰ পৰা পোৱা মেপিং প’ৰ্টসমূহ; পদক্ষেপ-দৈৰ্ঘ্য অনুমান কৰিবলৈ ব্যৱহাৰ কৰা হয়।

`NatClassifier::classify(&input)`-এ `NatReport { nat, mapped, stride }` ঘূৰাই দিয়ে। `stride` হৈছে অনুমান কৰা প’ৰ্ট পদক্ষেপ-দৈৰ্ঘ্য; অনুমান কৰিব নোৱাৰিলে ইয়াৰ মান 0।

### STUN পেকেট

`StunReq`-এ Binding Request সূচায়; ইয়াৰ ফিল্ডসমূহ হৈছে 12-বাইট `tx_id`, `change_ip`, `change_port` আৰু `add_fingerprint`। `encode_to(&mut buf)`-এ পেকেটত লিখি দৈৰ্ঘ্য ঘূৰাই দিয়ে, আৰু `decode_from(pkt)`-এ magic cookie আৰু FINGERPRINT যাচাই কৰে। `StunResp`-এ `mapped` আৰু `other` নামৰ দুটা বৈকল্পিক এণ্ডপইণ্ট বহন কৰে; ইয়াৰ এনকোডিং-ডিকোডিং ইণ্টাৰফেচো একে।

### প’ৰ্ট মেপিং

- `MapRequest` + `MapProtocol`: `encode_natpmp`-এ NAT-PMP অনুৰোধ আৰু `encode_pcp`-এ PCP অনুৰোধ তৈয়াৰ কৰে।
- `decode_natpmp_map` / `decode_pcp_map`: প্ৰতিক্ৰিয়া বিশ্লেষণ কৰি `MapLease` বা `PcpMapResponse` পোৱা যায়।
- `renew_after_sec`: লিজৰ ম্যাদ অনুসৰি পুনৰ নৱীকৰণৰ সময় নিৰ্ধাৰণ কৰে।

### ডিলে অনুমান

`EwmaRtt`-এ `record_ok(rtt_us)`-ৰ জৰিয়তে সফল নমুনাসমূহক সংকুচিত কৰে (alpha 1/4), `record_fail(now_ns)`-এ ঘাটিয়ালভাৱে পিছুৱাই কুলডাউন অৱস্থাত প্ৰৱেশ কৰায়, আৰু `in_cooldown`-এ এতিয়াও কুলডাউন চলি আছে নে নাই সেয়া পৰীক্ষা কৰে।

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)`-এ RTT-ৰ p75 মানক 1.5-ৰে গুণ কৰি নিৰ্ধাৰিত পৰিসৰৰ ভিতৰত ৰাখে; ইয়াক সমকালীন অনুৰোধৰ হেজিং-ডিলে হিচাপে ব্যৱহাৰ কৰা হয়। কোনো নমুনা নাথাকিলে `fallback` ঘূৰাই দিয়ে।

### সম্পৰ্কিত crate

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): বাইনাৰী পঢ়া-লিখা আৰু `Encode` / `Decode`।
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): শ্ৰেণীবিভাজনৰ ফলাফল ব্যৱহাৰ কৰি পঞ্চিং কৌশল নিৰ্বাচন কৰে।
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): 9-অৱস্থাৰ NAT গেটৱে অনুকৰণ কৰে।
