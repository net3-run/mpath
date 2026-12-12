# NAT व्यवहार वर्गीकरण र STUN एन्कोडिङ/डिकोडिङ

`mpath-nat` कुनै I/O नगर्ने NAT निर्धारण लाइब्रेरी हो: यसले STUN अन्वेषणबाट प्राप्त म्याप्ड ठेगानाहरूलाई 9 प्रकारका NAT व्यवहारमा व्यवस्थित गर्छ र पोर्ट अफसेटका आधारमा सममित NAT को पूर्वानुमान गर्न सकिन्छ कि सकिँदैन तथा सिधै पोर्ट-म्यापिङ होल पास गर्न सकिन्छ कि सकिँदैन भन्ने निर्धारण गर्छ।

यही crate ले RFC 5389 STUN बाइण्डिङ सन्देशको एन्कोडिङ/डिकोडिङ, NAT-PMP र PCP पोर्ट-म्यापिङ सन्देशको विश्लेषण, साथै समानान्तर अन्वेषणमा पुनःप्रयोग गर्न सकिने EWMA र हेजिङ विलम्बता गणना पनि उपलब्ध गराउँछ।

## प्रयोग र इन्टरफेस

```rust
//! STUN बाइण्डिङ सन्देशको एन्कोडिङ/डिकोडिङ र NAT व्यवहार वर्गीकरणको प्रदर्शन।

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

  // अनुरोध एन्कोड गरी फिर्ता पढेर FINGERPRINT र फिल्डहरू मेल खान्छन् कि खान्दैनन् जाँच गर्नुहोस्
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // म्याप्ड ठेगानासहितको प्रतिक्रिया निर्माण गरी डिकोड गर्नुहोस्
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

  // अवलोकनका आधारमा NAT व्यवहार निर्धारण गर्नुहोस्: म्यापिङ अपरिवर्तित रह्यो र IP/पोर्ट परिवर्तनसम्बन्धी कुनै प्रतिक्रिया प्राप्त भएन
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

पूर्ण कोड [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs) मा हेर्नुहोस्।

### `NatType`

RFC 5780 र पूर्वानुमानयोग्य चरणसहितका सममित NAT सँग मेल खाने 9 मान भएको एन्युम:

- `OpenInternet`: स्थानीय सार्वजनिक ठेगाना र म्याप्ड ठेगाना एउटै हुन्छन्।
- `NoPat`: सार्वजनिक IP हुन्छ, तर पोर्ट 1:1 अनुसार परिवर्तन गरिन्छ।
- `FullCone`, `Restricted`, `PortRestricted`: प्रयोगकर्ता-स्वतन्त्र म्यापिङ भएका कोन NAT हुन्; यिनको फरक इनबाउन्ड फिल्टरिङका सर्तमा हुन्छ।
- `Symmetric`: म्याप्ड पोर्ट गन्तव्य ठेगानाअनुसार परिवर्तन हुन्छ र अफसेट पूर्वानुमान गर्न सकिँदैन।
- `SymUdpFirewall`: पहिलेदेखि नै आउटबाउन्ड रेकर्ड भएका गन्तव्यलाई मात्र छुट दिन्छ; म्यापिङ आफैँ गन्तव्यअनुसार परिवर्तन हुँदैन।
- `SymmetricEasyInc`, `SymmetricEasyDec`: पोर्ट निश्चित धनात्मक/ऋणात्मक चरणमा बढ्छ; यी पूर्वानुमानयोग्य भएकाले पोर्ट स्प्रेइङका लागि प्रयोग गर्न सकिन्छ।

निर्धारण सहायक: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`। सिरियलाइजेसनका लागि `as_u8` / `from_u8` र `Encode` / `Decode` कार्यान्वयन गरिएका छन्।

### `NatClassifier`

`NatProbeInput` ले एउटा अन्वेषणका सबै कच्चा अवलोकनहरू प्राप्त गर्छ:

- `local_addr`: स्थानीय बाइण्डिङ ठेगाना।
- `mapped_primary`: मुख्य STUN एन्डपोइन्टले जनाएको बाह्य ठेगाना।
- `mapped_other`: एउटै स्थानीय socket बाट दोस्रो STUN एन्डपोइन्ट अनुरोध गर्दा प्राप्त म्यापिङ।
- `mapped_stun_li`: अनुरोधको क्रमअनुसार दर्ता गरिएका धेरै स्वतन्त्र STUN म्यापिङहरू।
- `recv_change_ip_port`, `recv_change_port`: RFC 5780 अनुसार IP परिवर्तन/पोर्ट परिवर्तनसहितका प्रतिक्रिया प्याकेटहरू प्राप्त भए कि भएनन्।
- `port_sample_li`: क्रमिक रूपमा गरिएका धेरै बाइण्डिङबाट प्राप्त म्याप्ड पोर्टहरू; यीबाट चरण अनुमान गरिन्छ।

`NatClassifier::classify(&input)` ले `NatReport { nat, mapped, stride }` फिर्ता गर्छ। `stride` अनुमानित पोर्ट चरण हो; अनुमान गर्न नसकिए 0 हुन्छ।

### STUN सन्देश

`StunReq` ले Binding Request जनाउँछ; यसका फिल्डहरू 12 बाइटको `tx_id`, `change_ip`, `change_port` र `add_fingerprint` हुन्। `encode_to(&mut buf)` ले सन्देश लेखेर लम्बाइ फिर्ता गर्छ, र `decode_from(pkt)` ले magic cookie तथा FINGERPRINT जाँच गर्छ। `StunResp` मा `mapped` र `other` गरी दुई वैकल्पिक एन्डपोइन्ट हुन्छन्; यसका एन्कोडिङ/डिकोडिङ इन्टरफेस पनि समान छन्।

### पोर्ट-म्यापिङ

- `MapRequest` + `MapProtocol`: `encode_natpmp` ले NAT-PMP अनुरोध र `encode_pcp` ले PCP अनुरोध उत्पन्न गर्छ।
- `decode_natpmp_map` / `decode_pcp_map`: प्रतिक्रिया विश्लेषण गरी `MapLease` वा `PcpMapResponse` प्राप्त गर्छ।
- `renew_after_sec`: लिज अवधिअनुसार नवीकरण गर्नुपर्ने समय दिन्छ।

### विलम्बता अनुमान

`EwmaRtt` ले `record_ok(rtt_us)` मार्फत सफल नमुनाहरूलाई संयोजन गर्छ (alpha 1/4), `record_fail(now_ns)` ले घाताङ्कीय रूपमा पछि हटेर कूलडाउन अवस्थामा प्रवेश गर्छ, र `in_cooldown` ले अझै कूलडाउनमा छ कि छैन जाँच गर्छ।

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` ले RTT को p75 लाई 1.5 गुणा गरी दिइएको सीमाभित्र राख्छ; यसलाई समानान्तर अनुरोधका लागि हेजिङ विलम्बताका रूपमा प्रयोग गरिन्छ। नमुना नभए `fallback` फिर्ता गर्छ।

### सम्बन्धित crate

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): बाइनरी रिड/राइट र `Encode` / `Decode`।
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): वर्गीकरणका परिणाम प्रयोग गरी होल-पासिङ रणनीति चयन गर्छ।
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): 9-अवस्थाको NAT गेटवे सिमुलेट गर्छ।
