# پۆلێنکردنی ڕەفتاری NAT و کۆدکردن/کۆدکردنەوەی STUN

`mpath-nat` کتێبخانەیەکی بێ I/O بۆ دیاریکردنی NATە: ناونیشانی مەپ کە بە پشکنینی STUN بەدەست هاتووە، بە 9 جۆر ڕەفتاری NAT ڕێک دەخات و بەپێی جیاوازیی پۆرت دیاری دەکات کە ئایا NATی سیمتریک پێشبینیکراوە یان نا و ئایا دەتوانرێت ڕاستەوخۆ پۆرت هەڵبکەنن.

هەمان crate هەروەها کۆدکردن/کۆدکردنەوەی پاکێتی بەستنی STUNی RFC 5389، شیکردنەوەی پاکێتەکانی مەپکردنی پۆرتی NAT-PMP و PCP، هەروەها EWMA و هەژمارکردنی دواخستنی هاوسەنگ بۆ پشکنینی هاوکات دابین دەکات.

## بەکارهێنان و ڕووکار

```rust
//! پیشاندانی کۆدکردن/کۆدکردنەوەی پاکێتی بەستنی STUN و پۆلێنکردنی ڕەفتاری NAT.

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

  // داواکارییەک کۆد بکە و بگەڕێنەوە بۆ خوێندنەوە، دواتر FINGERPRINT و مەیدانەکان پشتڕاست بکەرەوە
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // وەڵامێک دروست بکە کە ناونیشانی مەپ لەخۆ بگرێت و کۆدی بکەرەوە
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

  // بە ئەنجامە چاودێریکراوەکان ڕەفتاری NAT دیاری بکە: مەپ نەگۆڕاوە و هیچ وەڵامێکی گۆڕینی IP/پۆرت وەرنەگیراوە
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

کۆدی تەواو لە [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs) ببینە.

### `NatType`

ئەنومێرێک بە 9 بەها، کە لەگەڵ RFC 5780 و NATی سیمتریکی هەنگاوی پێشبینیکراو هاوتەریبە:

- `OpenInternet`: ناونیشانی گشتیی ناوخۆ و ناونیشانی مەپ یەکسانن.
- `NoPat`: IPی گشتییە، بەڵام پۆرت بە شێوەی 1:1 دەگۆڕدرێت.
- `FullCone`، `Restricted`، `PortRestricted`: NATی کۆنی مەپی سەربەخۆ لە کۆتایی؛ جیاوازییان لە مەرجەکانی پاڵاوتنی هاتوودایە.
- `Symmetric`: پۆرتی مەپ بەپێی ناونیشانی ئامانج دەگۆڕێت و جیاوازییەکە پێشبینیناکرێت.
- `SymUdpFirewall`: تەنها ئەو ئامانجانە ڕێگەپێدەدات کە پێشتر تۆماری دەرچوونیان هەیە؛ خودی مەپ بەپێی ئامانج نەگۆڕێت.
- `SymmetricEasyInc`، `SymmetricEasyDec`: پۆرت بە هەنگاوی جێگیر و ئەرێنی/نەرێنی زیاد دەبێت؛ پێشبینیکراوە و دەتوانرێت بۆ پاشەڕۆی پۆرت بەکاربهێنرێت.

یارمەتیدەری دیاریکردن: `is_open`، `is_cone`، `is_easy_sym`، `is_symmetric`. بۆ سێریالکردن `as_u8` / `from_u8` بەکاربهێنە؛ `Encode` / `Decode` جێبەجێ بکە.

### `NatClassifier`

`NatProbeInput` هەموو چاودێرییە سەرەتاییەکانی یەک پشکنین وەردەگرێت:

- `local_addr`: ناونیشانی بەستنی ناوخۆ.
- `mapped_primary`: ناونیشانی دەرەوە کە کۆتایی سەرەکیی STUN ڕاپۆرتی دەکات.
- `mapped_other`: مەپی بەدەستهاتوو لە داواکارییەکی کۆتایی دووەمی STUN بۆ هەمان socketی ناوخۆ.
- `mapped_stun_li`: چەند مەپی سەربەخۆی STUN کە بەپێی ڕیزبەندیی پرسیار تۆمار کراون.
- `recv_change_ip_port`، `recv_change_port`: ئایا پاکێتی گەڕانەوەی RFC 5780 بۆ گۆڕینی IP/گۆڕینی پۆرت گەیشتووە یان نا.
- `port_sample_li`: پۆرتە مەپکراوەکانی بەدەستهاتوو لە چەند بەستنی ڕیزبەندی، بۆ هەژمارکردنی هەنگاو.

`NatClassifier::classify(&input)`، `NatReport { nat, mapped, stride }` دەگەڕێنێتەوە. `stride` هەنگاوی پێشبینیکراوی پۆرتە؛ ئەگەر نەکرێت هەژمار بکرێت، بەهاکەی 0ە.

### پاکێتەکانی STUN

`StunReq` نوێنەرایەتی Binding Request دەکات؛ مەیدانەکانی بریتین لە `tx_id`ی 12 بایتی، `change_ip`، `change_port` و `add_fingerprint`. `encode_to(&mut buf)` پاکێتەکە دەنووسێت و درێژییەکە دەگەڕێنێتەوە؛ `decode_from(pkt)` magic cookie و FINGERPRINT پشتڕاست دەکاتەوە. `StunResp` دوو کۆتاییی هەڵبژاردەی `mapped` و `other` لەخۆ دەگرێت و ڕووکارەکانی کۆدکردن/کۆدکردنەوەی یەکسانن.

### مەپکردنی پۆرت

- `MapRequest` + `MapProtocol`: `encode_natpmp` داواکاریی NAT-PMP دروست دەکات، `encode_pcp` داواکاریی PCP دروست دەکات.
- `decode_natpmp_map` / `decode_pcp_map`: وەڵامەکە شیک دەکەنەوە و `MapLease` یان `PcpMapResponse` بەدەست دەهێنن.
- `renew_after_sec`: بەپێی ماوەی کرێکردن کاتی نوێکردنەوە دیاری دەکات.

### خەمڵاندنی دواخستن

`EwmaRtt` بە `record_ok(rtt_us)` نموونە سەرکەوتووەکان کۆ دەکاتەوە (alpha بریتییە لە 1/4)، بە `record_fail(now_ns)` بە شێوەی ئەکسپۆنەنسیەل دوا دەکەوێت و دەچێتە دۆخی ساردکردنەوە، و `in_cooldown` دەپرسێت کە ئایا هێشتا لە دۆخی ساردکردنەوەدایە یان نا.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` p75ی RTT وەردەگرێت و بە 1.5 لێی دەکات، پاشان لە نێوان مەودای دیاریکراودا ڕادەگرێت؛ وەک دواخستنی هاوسەنگ بۆ داواکارییە هاوکاتەکان بەکاربهێنرێت. ئەگەر هیچ نموونەیەک نەبێت، `fallback` دەگەڕێنێتەوە.

### crateە پەیوەندیدارەکان

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): خوێندنەوە/نووسینی باینری و `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): بەکارهێنانی ئەنجامەکانی پۆلێنکردن بۆ هەڵبژاردنی ستراتیژی هەڵکەندنی پۆرت.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): شبیه‌سازیی دەرگای NAT بە 9 دۆخ.
