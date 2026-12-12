# NAT व्यवहार वर्गीकरण और STUN एन्कोडिंग/डिकोडिंग

`mpath-nat` एक I/O-रहित NAT निर्धारण लाइब्रेरी है: यह STUN जाँच से प्राप्त मैपिंग पतों को 9 प्रकार के NAT व्यवहारों में व्यवस्थित करती है, और पोर्ट ऑफ़सेट के आधार पर यह निर्धारित करती है कि सिमेट्रिक NAT का अनुमान लगाया जा सकता है या नहीं, और क्या सीधे होल-पंचिंग की जा सकती है।

यही crate RFC 5389 STUN बाइंडिंग संदेशों की एन्कोडिंग/डिकोडिंग, NAT-PMP और PCP पोर्ट-मैपिंग संदेशों के विश्लेषण, साथ ही समवर्ती जाँचों के पुन: उपयोग के लिए EWMA और हेजिंग विलंबता गणना भी प्रदान करता है।

## उपयोग और इंटरफ़ेस

```rust
//! STUN बाइंडिंग संदेशों की एन्कोडिंग/डिकोडिंग और NAT व्यवहार वर्गीकरण का प्रदर्शन।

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

  // अनुरोध को एन्कोड करें और वापस पढ़ें, FINGERPRINT और फ़ील्ड की संगति सत्यापित करें
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // मैपिंग पता ले जाने वाला रिस्पॉन्स बनाएँ और उसे डिकोड करें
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

  // अवलोकन परिणामों से NAT व्यवहार निर्धारित करें: मैपिंग अपरिवर्तित है और IP/पोर्ट परिवर्तन वाला कोई रिस्पॉन्स प्राप्त नहीं हुआ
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

पूरा कोड [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs) में देखें।

### `NatType`

9 मानों वाला एक एनम, जो RFC 5780 और अनुमानित चरण वाले सिमेट्रिक NAT के अनुरूप है:

- `OpenInternet`: स्थानीय सार्वजनिक पता और मैपिंग पता समान हैं।
- `NoPat`: सार्वजनिक IP है, लेकिन पोर्ट को 1:1 से संशोधित किया गया है।
- `FullCone`, `Restricted`, `PortRestricted`: एंडपॉइंट-स्वतंत्र मैपिंग वाले कोन NAT, जिनका अंतर इनबाउंड फ़िल्टरिंग शर्तों में है।
- `Symmetric`: मैपिंग पोर्ट गंतव्य पते के साथ बदलता है, और ऑफ़सेट का अनुमान नहीं लगाया जा सकता।
- `SymUdpFirewall`: केवल उन गंतव्यों को अनुमति देता है जिनका पहले से आउटबाउंड रिकॉर्ड है; मैपिंग स्वयं गंतव्य के साथ नहीं बदलता।
- `SymmetricEasyInc`, `SymmetricEasyDec`: पोर्ट एक निश्चित सकारात्मक/नकारात्मक चरण के अनुसार बढ़ता है, जिसका अनुमान लगाया जा सकता है और जिसका उपयोग पोर्ट स्प्रे के लिए किया जा सकता है।

निर्धारण सहायता: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`। सीरियलाइज़ेशन के लिए `as_u8` / `from_u8` का उपयोग करें, और `Encode` / `Decode` को लागू करें।

### `NatClassifier`

`NatProbeInput` एक जाँच के सभी कच्चे अवलोकन प्राप्त करता है:

- `local_addr`: स्थानीय बाइंडिंग पता।
- `mapped_primary`: मुख्य STUN एंडपॉइंट द्वारा रिपोर्ट किया गया बाहरी पता।
- `mapped_other`: उसी स्थानीय सॉकेट से दूसरे STUN एंडपॉइंट का अनुरोध करने पर प्राप्त मैपिंग।
- `mapped_stun_li`: क्वेरी क्रम के अनुसार रिकॉर्ड किए गए कई स्वतंत्र STUN मैपिंग।
- `recv_change_ip_port`, `recv_change_port`: क्या RFC 5780 के IP/पोर्ट परिवर्तन वाले रिटर्न पैकेट पहुँचे।
- `port_sample_li`: कई क्रमिक बाइंडिंग से प्राप्त मैपिंग पोर्ट, जिसका उपयोग चरण का अनुमान लगाने के लिए किया जाता है।

`NatClassifier::classify(&input)` एक `NatReport { nat, mapped, stride }` लौटाता है। `stride` अनुमानित पोर्ट चरण है; यदि अनुमान नहीं लगाया जा सकता तो यह 0 होता है।

### STUN संदेश

`StunReq` एक Binding Request को दर्शाता है, जिसके फ़ील्ड 12-बाइट `tx_id`, `change_ip`, `change_port` और `add_fingerprint` हैं। `encode_to(&mut buf)` संदेश को लिखता है और लंबाई लौटाता है; `decode_from(pkt)` magic cookie और FINGERPRINT को सत्यापित करता है। `StunResp` में `mapped` और `other` दो वैकल्पिक एंडपॉइंट होते हैं, और इसके एन्कोडिंग/डिकोडिंग इंटरफ़ेस समान हैं।

### पोर्ट-मैपिंग

- `MapRequest` + `MapProtocol`: `encode_natpmp` NAT-PMP अनुरोध उत्पन्न करता है, और `encode_pcp` PCP अनुरोध उत्पन्न करता है।
- `decode_natpmp_map` / `decode_pcp_map`: रिस्पॉन्स का विश्लेषण करते हैं और `MapLease` या `PcpMapResponse` प्राप्त करते हैं।
- `renew_after_sec`: लीज अवधि के आधार पर नवीनीकरण का समय देता है।

### विलंबता

`EwmaRtt` `record_ok(rtt_us)` का उपयोग कर सफल नमूनों को सहीबंद करता है（alpha 1/4 है）, `record_fail(now_ns)` घातांकीय विलंबन से शीतलन में प्रवेश करता है, `in_cooldown` जाँचता है कि अभी भी शीतलन में है या नहीं।

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` RTT के p75 को 1.5 से गुणा करता है, इसे दिए गए अंतराल के भीतर सीमित करता है, और समानांतर अनुरोधों के हेजिंग विलंबन के रूप में उपयोग करता है; नमूना अनुपस्थित होने पर `fallback` लौटाता है।

### संबंधित crate

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)：द्विआधारी पठन-लेखन और `Encode` / `Decode`।
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：वर्गीकरण परिणामों का उपयोग कर पंचिंग रणनीति का चयन करता है।
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：9-अवस्था NAT गेटवे का अनुकरण करता है।
