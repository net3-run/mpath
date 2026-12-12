# NAT ప్రవర్తన వర్గీకరణ మరియు STUN ఎన్‌కోడింగ్/డీకోడింగ్

`mpath-nat` అనేది I/O లేని NAT నిర్ధారణ లైబ్రరీ: STUN పరీక్ష ద్వారా పొందిన మ్యాపింగ్ చిరునామాలను 9 రకాల NAT ప్రవర్తనలుగా సంస్థీకరిస్తుంది, పోర్ట్ ఆఫ్‌సెట్ ఆధారంగా సిమెట్రిక్ NAT అంచనా వేయదగినదా, నేరుగా హోల్-పంచింగ్ చేయవచ్చా అనేది నిర్ణయిస్తుంది.

అదే crateలో RFC 5389 STUN బైండింగ్ ప్యాకెట్ల ఎన్‌కోడింగ్/డీకోడింగ్, NAT-PMP మరియు PCP పోర్ట్ మ్యాపింగ్ ప్యాకెట్ల విశ్లేషణ, అలాగే సమకాలిక పరీక్షలకు పునఃఉపయోగించగల EWMA మరియు హెడ్జింగ్ ఆలస్య గణనలు కూడా అందుబాటులో ఉన్నాయి.

## ఉపయోగం మరియు ఇంటర్‌ఫేస్

```rust
//! STUN బైండింగ్ ప్యాకెట్ల ఎన్‌కోడింగ్/డీకోడింగ్ మరియు NAT ప్రవర్తన వర్గీకరణను ప్రదర్శిస్తుంది.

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

  // అభ్యర్థనను ఎన్‌కోడ్ చేసి తిరిగి చదివి, FINGERPRINT మరియు ఫీల్డ్‌లు సరిపోలుతున్నాయో ధృవీకరించండి
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // మ్యాపింగ్ చిరునామాను కలిగిన ప్రతిస్పందనను నిర్మించి డీకోడ్ చేయండి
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

  // పరిశీలన ఫలితాల ఆధారంగా NAT ప్రవర్తనను నిర్ణయించండి: మ్యాపింగ్ మారలేదు, IP/పోర్ట్ మార్పును సూచించే ప్రతిస్పందన కూడా లభించలేదు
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

సంపూర్ణ కోడ్‌కు [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs) చూడండి.

### `NatType`

RFC 5780 మరియు అంచనా వేయదగిన అడుగు పొడవు గల సిమెట్రిక్ NATలకు అనుగుణమైన 9 విలువల ఎన్యుమరేషన్:

- `OpenInternet`: స్థానిక పబ్లిక్ చిరునామా మరియు మ్యాపింగ్ చిరునామా ఒకటే.
- `NoPat`: పబ్లిక్ IP ఉంది, కానీ పోర్ట్‌ను 1:1గా మార్చారు.
- `FullCone`, `Restricted`, `PortRestricted`: ఎండ్‌పాయింట్‌తో సంబంధం లేని కోన్ NATలు; వీటి మధ్య తేడా ఇన్‌బౌండ్ ఫిల్టరింగ్ షరతుల్లో ఉంటుంది.
- `Symmetric`: మ్యాపింగ్ పోర్ట్ లక్ష్య చిరునామాకు అనుగుణంగా మారుతుంది, ఆఫ్‌సెట్‌ను అంచనా వేయలేరు.
- `SymUdpFirewall`: ఇప్పటికే ఉన్న అవుట్‌బౌండ్ రికార్డులు ఉన్న లక్ష్యాలకు మాత్రమే అనుమతిస్తుంది; మ్యాపింగ్ లక్ష్యాన్ని బట్టి మారదు.
- `SymmetricEasyInc`, `SymmetricEasyDec`: పోర్ట్‌లు స్థిరమైన ధనాత్మక/ఋణాత్మక అడుగు పొడవుతో పెరుగుతాయి; వీటిని అంచనా వేయవచ్చు, పోర్ట్ స్ప్రేయింగ్‌కు ఉపయోగించవచ్చు.

నిర్ణయ సహాయక పద్ధతులు: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. సీరియలైజేషన్‌కు `as_u8` / `from_u8`లు ఉపయోగిస్తారు; `Encode` / `Decode`లను అమలు చేస్తుంది.

### `NatClassifier`

`NatProbeInput` ఒక పరీక్షకు సంబంధించిన అన్ని మూల పరిశీలనలను స్వీకరిస్తుంది:

- `local_addr`: స్థానిక బైండింగ్ చిరునామా.
- `mapped_primary`: ప్రధాన STUN ఎండ్‌పాయింట్ నివేదించిన బాహ్య చిరునామా.
- `mapped_other`: అదే స్థానిక socket నుంచి రెండవ STUN ఎండ్‌పాయింట్‌ను అభ్యర్థించడం ద్వారా పొందిన మ్యాపింగ్.
- `mapped_stun_li`: అన్వేషణ క్రమం ప్రకారం నమోదు చేసిన అనేక స్వతంత్ర STUN మ్యాపింగ్‌లు.
- `recv_change_ip_port`, `recv_change_port`: RFC 5780 IP మార్పు/పోర్ట్ మార్పు ప్రతిస్పందన ప్యాకెట్లు వచ్చాయో లేదో సూచిస్తాయి.
- `port_sample_li`: క్రమబద్ధంగా చేసిన అనేక బైండింగ్‌ల ద్వారా పొందిన మ్యాపింగ్ పోర్ట్‌లు; అడుగు పొడవును అంచనా వేయడానికి ఉపయోగిస్తారు.

`NatClassifier::classify(&input)` `NatReport { nat, mapped, stride }`ను తిరిగి ఇస్తుంది. `stride` అనేది అంచనా వేసిన పోర్ట్ అడుగు పొడవు; అంచనా వేయలేకపోతే 0 అవుతుంది.

### STUN ప్యాకెట్లు

`StunReq` అనేది Binding Requestను సూచిస్తుంది; దీని ఫీల్డ్‌లు 12 బైట్ల `tx_id`, `change_ip`, `change_port` మరియు `add_fingerprint`. `encode_to(&mut buf)` ప్యాకెట్‌లోకి రాసి పొడవును తిరిగి ఇస్తుంది; `decode_from(pkt)` magic cookie మరియు FINGERPRINTను ధృవీకరిస్తుంది. `StunResp`లో `mapped`, `other` అనే రెండు ఎంపిక ఎండ్‌పాయింట్‌లు ఉంటాయి; ఎన్‌కోడింగ్/డీకోడింగ్ ఇంటర్‌ఫేస్ కూడా అదే.

### పోర్ట్ మ్యాపింగ్

- `MapRequest` + `MapProtocol`: `encode_natpmp` NAT-PMP అభ్యర్థనను, `encode_pcp` PCP అభ్యర్థనను రూపొందిస్తుంది.
- `decode_natpmp_map` / `decode_pcp_map`: ప్రతిస్పందనను విశ్లేషించి `MapLease` లేదా `PcpMapResponse`ను పొందుతాయి.
- `renew_after_sec`: లీజ్ ధరి ఆధారంగా పునరుద్ధరణ సమయాన్ని నిర్దేశిస్తుంది.

### ఆలస్య అంచనా

`EwmaRtt` `record_ok(rtt_us)` ద్వారా విజయవంతమైన నమూనాలను సంకలనం చేస్తుంది (alpha 1/4), `record_fail(now_ns)` ఘాతీయంగా వాయిదా వేసి కూల్‌డౌన్‌లోకి ప్రవేశిస్తుంది, `in_cooldown` ఇంకా కూల్‌డౌన్‌లో ఉందో లేదో తెలుసుకుంటుంది.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` RTTలోని p75 విలువను 1.5తో గుణించి, ఇవ్వబడిన పరిధిలోకి పరిమితం చేసి సమకాలిక అభ్యర్థనల కోసం హెడ్జింగ్ ఆలస్యంగా ఉపయోగిస్తుంది; నమూనాలు లేకపోతే `fallback`ను తిరిగి ఇస్తుంది.

### సంబంధిత crateలు

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): బైనరీ రీడింగ్/రైటింగ్ మరియు `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): వర్గీకరణ ఫలితాలను ఉపయోగించి హోల్-పంచింగ్ వ్యూహాన్ని ఎంచుకుంటుంది.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): 9-స్థితిల NAT గేట్‌వేను అనుకరిస్తుంది.
