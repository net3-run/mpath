# NAT वर्तनाचे वर्गीकरण आणि STUN एन्कोडिंग-डिकोडिंग

`mpath-nat` ही I/O-रहित NAT निर्धारण लायब्ररी आहे: ती STUN तपासणीतून मिळालेल्या मॅपिंग पत्त्यांची ९ प्रकारच्या NAT वर्तनांमध्ये सूचीबद्धता करते आणि पोर्ट ऑफसेटच्या आधारे सममित NAT चा अंदाज लावता येतो की नाही, तसेच थेट पंचिंग करता येतो की नाही हे ठरवते.

याच crate मध्ये RFC 5389 STUN बाइंडिंग संदेशांचे एन्कोडिंग-डिकोडिंग, NAT-PMP आणि PCP पोर्ट-मॅपिंग संदेशांचे विश्लेषण, तसेच समकालिक तपासण्यांसाठी पुनर्वापर करता येणारी EWMA आणि हेजिंग विलंबाची गणनाही उपलब्ध आहे.

## वापर आणि इंटरफेस

```rust
//! STUN बाइंडिंग संदेशांचे एन्कोडिंग-डिकोडिंग आणि NAT वर्तनाचे वर्गीकरण दर्शवते.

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

  // विनंती एन्कोड करून परत वाचा आणि FINGERPRINT तसेच फील्ड्सची जुळणी पडताळा
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // मॅपिंग पत्ता असलेला प्रतिसाद तयार करून त्याचे डिकोडिंग करा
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

  // निरीक्षणांवरून NAT वर्तन निश्चित करा: मॅपिंग अपरिवर्तित आहे आणि IP/पोर्ट बदलण्याचा प्रतिसाद मिळालेला नाही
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

संपूर्ण कोड [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs) मध्ये पाहा.

### `NatType`

RFC 5780 आणि अंदाज लावता येणाऱ्या पायऱ्यांसह सममित NAT शी जुळणाऱ्या ९ मूल्यांचे enumeration:

- `OpenInternet`: स्थानिक सार्वजनिक पत्ता आणि मॅपिंग पत्ता समान आहेत.
- `NoPat`: सार्वजनिक IP आहे, परंतु पोर्ट 1:1 प्रमाणात बदलले आहे.
- `FullCone`, `Restricted`, `PortRestricted`: एंडपॉइंटपासून स्वतंत्र मॅपिंग असलेले कोनिक NAT; त्यांच्यातील फरक इनबाउंड फिल्टरिंगच्या अटींमध्ये आहे.
- `Symmetric`: मॅपिंग पोर्ट गंतव्य पत्त्यानुसार बदलते आणि ऑफसेटचा अंदाज लावता येत नाही.
- `SymUdpFirewall`: केवळ आधीच आउटबाउंड नोंद असलेल्या गंतव्यांना परवानगी देते; मॅपिंग स्वतः गंतव्यानुसार बदलत नाही.
- `SymmetricEasyInc`, `SymmetricEasyDec`: पोर्ट निश्चित सकारात्मक/नकारात्मक पायरीने वाढते; त्यांचा अंदाज लावता येतो आणि पोर्ट स्प्रेइंगसाठी वापरता येतो.

निर्धारणासाठी साहाय्यक पद्धती: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. सीरियलायझेशनसाठी `as_u8` / `from_u8` आणि `Encode` / `Decode` कार्यान्वयन उपलब्ध आहेत.

### `NatClassifier`

`NatProbeInput` एका तपासणीतील सर्व मूळ निरीक्षणे स्वीकारते:

- `local_addr`: स्थानिक बाइंडिंग पत्ता.
- `mapped_primary`: मुख्य STUN एंडपॉइंटने सांगितलेला बाह्य पत्ता.
- `mapped_other`: त्याच स्थानिक socket वरून दुसऱ्या STUN एंडपॉइंटकडे विनंती केल्यावर मिळालेले मॅपिंग.
- `mapped_stun_li`: विचारणेच्या क्रमाने नोंदवलेली अनेक स्वतंत्र STUN मॅपिंगे.
- `recv_change_ip_port`, `recv_change_port`: RFC 5780 मधील IP/पोर्ट बदलणाऱ्या परतीच्या पॅकेटने पोहोचले की नाही.
- `port_sample_li`: अनेक क्रमिक बाइंडिंगांतून मिळालेली मॅपिंग पोर्टे, ज्यांचा वापर पायरीचा अंदाज लावण्यासाठी केला जातो.

`NatClassifier::classify(&input)` ही पद्धत `NatReport { nat, mapped, stride }` परत करते. `stride` ही अंदाजित पोर्ट पायरी आहे; अंदाज लावता आला नसेल तर ती 0 असते.

### STUN संदेश

`StunReq` हे Binding Request दर्शवते; त्याच्या फील्ड्समध्ये 12-बाइट `tx_id`, `change_ip`, `change_port` आणि `add_fingerprint` यांचा समावेश आहे. `encode_to(&mut buf)` संदेश लिहून त्याची लांबी परत करते, तर `decode_from(pkt)` magic cookie आणि FINGERPRINT तपासते. `StunResp` मध्ये `mapped` आणि `other` या दोन पर्यायी एंडपॉइंट्स असतात आणि त्याचे एन्कोडिंग-डिकोडिंग इंटरफेसही समान आहे.

### पोर्ट मॅपिंग

- `MapRequest` + `MapProtocol`: `encode_natpmp` NAT-PMP विनंती तयार करते आणि `encode_pcp` PCP विनंती तयार करते.
- `decode_natpmp_map` / `decode_pcp_map`: प्रतिसादांचे विश्लेषण करून `MapLease` किंवा `PcpMapResponse` मिळवतात.
- `renew_after_sec`: भाडेकालावधीनुसार पुनर्नवीनीकरणाची वेळ देते.

### विलंबाचा अंदाज

`EwmaRtt` ही `record_ok(rtt_us)` वापरून यशस्वी नमुने एकत्रित करते (alpha 1/4), `record_fail(now_ns)` घातांकीय प्रमाणात विलंब वाढवून कूलडाउनमध्ये प्रवेश करते आणि `in_cooldown` अद्याप कूलडाउन सुरू आहे की नाही ते तपासते.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` ही RTT चे p75 मूल्य घेऊन ते 1.5 ने गुणते आणि दिलेल्या परासात मर्यादित करते; हे मूल्य समकालिक विनंत्यांसाठी हेजिंग विलंब म्हणून वापरले जाते. नमुने उपलब्ध नसल्यास `fallback` परत करते.

### संबंधित crate

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): बाइनरी वाचन-लेखन आणि `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): वर्गीकरणाच्या निष्कर्षांच्या आधारे पंचिंग धोरण निवडते.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): ९-अवस्थांचे NAT गेटवे अनुकरण करते.
