# NAT ھەرىكەت تۈرگە ئايرىش ۋە STUN كودلاش-كوددىن چىقىرىش

`mpath-nat` بولسا I/O سىز بولمىغان NAT بەلگىلەش كىتابخانىسى: STUN تەكشۈرۈشىدىن ئېرىشكەن مېپىلانغان ئادرېسلارنى 9 خىل NAT ھەرىكەت تۈرىگە تۈزۈپ، پورت ئارىلىقىغا قاراپ سىممېترىك NAT نىڭ مۆلچەرلەشكە بولىدىغان-بولمايدىغانلىقى ۋە بىۋاسىتە تونېل ئېچىشقا بولىدىغان-بولمايدىغانلىقىنى بەلگىلەيدۇ.

ئوخشاش crate دا RFC 5389 STUN باغلىنىش باغلاملىرىنى كودلاش-كوددىن چىقىرىش، NAT-PMP ۋە PCP پورت مېپىلاش باغلاملىرىنى تەھلىل قىلىش، شۇنداقلا قوشۇمچە تەكشۈرۈشلەردە قايتا ئىشلىتىلىدىغان EWMA ۋە تەڭپۇڭلاشتۇرۇش كېچىكىش ھېسابلاش ئىقتىدارلىرىمۇ بار.

## ئىشلىتىش ۋە ئارايۈز

```rust
//! STUN باغلىنىش باغلاملىرىنىڭ كودلاش-كوددىن چىقىرىلىشى ۋە NAT ھەرىكەت تۈرگە ئايرىلىشىنى كۆرسىتىش.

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

  // سوراشنى كودلاپ قايتا ئوقۇش، FINGERPRINT ۋە مەيدانلارنىڭ ماسلىقىنى تەكشۈرۈش
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // مېپىلانغان ئادرېسنى ئۆز ئىچىگە ئالغان جاۋابنى قۇرۇپ، كوددىن چىقىرىش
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

  // كۆزىتىش نەتىجىسىگە ئاساسەن NAT ھەرىكەت تۈرىنى بەلگىلەش: مېپىلاش ئۆزگەرمىگەن ۋە IP/پورت ئۆزگەرتىش جاۋابى كەلمىگەن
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

پۈتۈن كودنى [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs) دىن كۆرۈڭ.

### `NatType`

RFC 5780 ۋە مۆلچەرلەشكە بولىغان قەدەملىك سىممېترىك NAT غا ماس كېلىدىغان 9 قىممەتلىك ئېنۇمېرات:

- `OpenInternet`: يەرلىك ئاممىۋى ئادرېس بىلەن مېپىلانغان ئادرېس ئوخشاش.
- `NoPat`: ئاممىۋى IP بار، ئەمما پورت 1:1 قىلىپ ئۆزگەرتىلگەن.
- `FullCone`、`Restricted`、`PortRestricted`: ئۇچ نۇقتىدىن مۇستەقىل مېپىلاش قىلىدىغان كونۇس شەكىللىك NAT؛ پەرقى كىرىش سۈزۈش شەرتلىرىدە.
- `Symmetric`: مېپىلانغان پورت نىشان ئادرېسقا قاراپ ئۆزگىرىدۇ، ئارىلىقى مۆلچەرلەشكە بولمايدۇ.
- `SymUdpFirewall`: پەقەت ئاللىقاچان چىقىش خاتىرىسى بار نىشانلارنىلا ئۆتكۈزىدۇ، مېپىلاشنىڭ ئۆزى نىشانغا قاراپ ئۆزگەرمەيدۇ.
- `SymmetricEasyInc`、`SymmetricEasyDec`: پورت مۇقىم مۇسبەت/مەنپىي قەدەم بويىچە ئاشىدۇ؛ مۆلچەرلەشكە بولىدۇ ۋە پورت چېچىشقا ئىشلىتىلىدۇ.

بەلگىلەشكە ياردەمچى فۇنكسىيەلەر: `is_open`、`is_cone`、`is_easy_sym`、`is_symmetric`. سېرېياللاشتۇرۇش ئۈچۈن `as_u8` / `from_u8` ئىشلىتىلىدۇ، `Encode` / `Decode` ئەمەلگە ئاشۇرۇلغان.

### `NatClassifier`

`NatProbeInput` بىر قېتىملىق تەكشۈرۈشتىكى بارلىق ئەسلى كۆزىتىش سانلىق مەلۇماتلىرىنى قوبۇل قىلىدۇ:

- `local_addr`: يەرلىك باغلىنىش ئادرېسى.
- `mapped_primary`: ئاساسىي STUN ئۇچ نۇقتىسى دوكلات قىلغان سىرتقى ئادرېس.
- `mapped_other`: ئوخشاش يەرلىك socket ئىككىنچى STUN ئۇچ نۇقتىسىدىن سۈرۈپ ئالغان مېپىلاش.
- `mapped_stun_li`: سوراش تەرتىپى بويىچە خاتىرىلەنگەن بىر نەچچە مۇستەقىل STUN مېپىلاشى.
- `recv_change_ip_port`、`recv_change_port`: RFC 5780 بويىچە IP/پورت ئۆزگەرتىش جاۋابىنىڭ يېتىپ كەلگەن-كەلمىگەنلىكى.
- `port_sample_li`: بىر قېتىمدىن كېيىنكى باغلىنىشلاردىن ئېرىشكەن مېپىلانغان پورتلار؛ قەدەم ئۇزۇنلۇقىنى مۆلچەرلەشكە ئىشلىتىلىدۇ.

`NatClassifier::classify(&input)` `NatReport { nat, mapped, stride }` نى قايتۇرىدۇ. `stride` مۆلچەرلەنگەن پورت قەدەم ئۇزۇنلۇقى؛ مۆلچەرلەش مۇمكىن بولمىسا 0 بولىدۇ.

### STUN باغلاملىرى

`StunReq` Binding Request نى ئىپادىلەيدۇ؛ مەيدانلىرى 12 بايتلىق `tx_id`、`change_ip`、`change_port` ۋە `add_fingerprint`. `encode_to(&mut buf)` باغلامنى يېزىپ، ئۇزۇنلۇقىنى قايتۇرىدۇ؛ `decode_from(pkt)` magic cookie ۋە FINGERPRINT نى تەكشۈرىدۇ. `StunResp` `mapped` ۋە `other` دېگەن ئىككى تاللانما ئۇچ نۇقتىنى ئۆز ئىچىگە ئالىدۇ، كودلاش-كوددىن چىقىرىش ئارايۈزى ئوخشاش.

### پورت مېپىلاش

- `MapRequest` + `MapProtocol`: `encode_natpmp` NAT-PMP سوراشنى، `encode_pcp` بولسا PCP سوراشنى ھاسىل قىلىدۇ.
- `decode_natpmp_map` / `decode_pcp_map`: جاۋابنى تەھلىل قىلىپ، `MapLease` ياكى `PcpMapResponse` غا ئايلاندۇرىدۇ.
- `renew_after_sec`: ئىجارە مۇددىتىگە ئاساسەن يېڭىلاش ۋاقتىنى ھېسابلايدۇ.

### كېچىكىش مۆلچەرلەش

`EwmaRtt` `record_ok(rtt_us)` ئارقىلىق مۇۋەپپەقىيەتلىك نۇمۇنىلارنى بىرلەشتۈرىدۇ (alpha 1/4)، `record_fail(now_ns)` ئېكسپونېنسىيال كېچىكتۈرۈش ئارقىلىق سوۋۇتۇش ھالىتىگە كىرىدۇ، `in_cooldown` بولسا ھازىرمۇ سوۋۇتۇش ھالىتىدە ئىكەنلىكىنى سورايدۇ.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` RTT نىڭ p75 قىممىتىنى 1.5 كە كۆپەيتىپ، بەلگىلەنگەن دائىرىگە قىستۇرىدۇ؛ قوشۇمچە سوراشلارنىڭ تەڭپۇڭلاشتۇرۇش كېچىكىشى قىلىپ ئىشلىتىلىدۇ. نۇمۇنە بولمىسا `fallback` نى قايتۇرىدۇ.

### مۇناسىۋەتلىك crate لار

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): ئىككىلىك سان ئوقۇش-يېزىش ۋە `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): تۈرگە ئايرىش نەتىجىسىگە ئاساسەن تونېل ئېچىش ئىستراتېگىيەسىنى تاللايدۇ.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): 9 ھالەتلىك NAT شەۋكەت گەۋدىسىنى تەقلىد قىلىدۇ.
