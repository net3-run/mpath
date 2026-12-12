# रनटाइमपासून स्वतंत्र NAT पंचिंग समन्वय

`mpath-punch` NAT नंतर दोन मार्ग जोडण्यासाठी जबाबदार आहे: दोन्ही बाजूंचे NAT प्रकार आणि उमेदवार पत्ते देवाणघेवाण करणे, थेट, कोनिक, सममित किंवा रिले धोरण निवडणे, आणि शोध यशस्वी झाल्यानंतर सत्राला थेट देता येणारा दुवा उपलब्ध करून देणे; UDP उपलब्ध नसल्यास TCP वापरून दोन्ही मार्ग एकाच वेळी उघडता येतात.

crate स्वतः socket किंवा क्लॉकशी संबंध ठेवत नाही; सर्व I/O `PunchHost` मधून आणि सर्व सिग्नलिंग `PunchSignal` मधून इंजेक्ट केली जाते. त्यामुळे हेच धोरण वास्तविक `hio` रनटाइमवरील [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) मध्येही आणि नियतात्मक सिम्युलेटर [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) मध्येही चालवता येते.

## वापर आणि इंटरफेस

```rust
//! दोन्ही बाजूंच्या NAT प्रकारांनुसार पंचिंग धोरण निवडण्याचे आणि पंचिंग शोध संदेशांची पडताळणी करण्याचे प्रदर्शन.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // कोनिक NAT आणि पूर्वानुमान करता येणाऱ्या सममित NAT यांच्यात सममित बाजूच्या पोर्टचे पूर्वानुमान वापरले जाते.
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // शोध पॅकेट निश्चितपणे 32 बाइट्सचे असून त्यात magic आणि CRC32 पडताळणी असते.
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // समोरची बाजू स्वतःचा nonce वापरून Pong प्रतिसाद देते.
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

संपूर्ण कोडसाठी [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs) पाहा.

### धोरण निवड

`select_punch_method(local, remote)` दोन्ही बाजूंचे `NatType` `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) मध्ये संक्षिप्त करते आणि निर्णय-सारणी तपासून `PunchMethod` मिळवते:

- `Direct`: दोन्ही बाजू सार्वजनिक नेटवर्कवर असल्यास थेट कनेक्शन.
- `Cone`: एकही बाजू Open असल्यास किंवा दोन्ही बाजू Cone असल्यास.
- `SymToCone`: Cone आणि सममित NAT यांचे संयोजन.
- `BothEasySym`: दोन्ही बाजू पूर्वानुमान करता येणाऱ्या पायरीच्या सममित NAT असल्यास.
- `TcpSimOpen`: UDP मार्ग उपलब्ध नसताना कॉलर स्वतंत्रपणे `TcpPuncher` निवडतो; निर्णय-सारणी हे मूल्य परत करत नाही.
- `RelayOnly`: एकही बाजू अज्ञात किंवा Hard Sym असल्यास केवळ रिले वापरता येते.

### `PunchProfile` आणि उमेदवार पत्ते

`PunchProfile` मध्ये `nat`, पूर्वानुमान पायरी `stride`, संघर्ष निर्णयासाठी `nonce` आणि कमाल `MAX_CANDIDATE_CNT` इतके `Candidate` समाविष्ट असतात. प्रत्येक `Candidate` मध्ये `LinkAddr`, प्राधान्यक्रम आणि तो रिफ्लेक्टेड पत्ता आहे की नाही हे समाविष्ट असते. ते `Encode` / `Decode` लागू करते आणि थेट नियंत्रण-संदेशाच्या पेलोडमध्ये समाविष्ट करता येते.

### `PunchPacket`

निश्चित 32-बाइट्सच्या शोध पॅकेटमध्ये magic आणि आवृत्तीनंतर अनुक्रमे `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce` आणि `seq` येतात; शेवटचे 4 बाइट्स CRC32 साठी असतात.

- `ping(session_token, sender_nonce, seq)` शोध संदेश तयार करते.
- `pong(local_nonce)` प्रतिसाद संदेश तयार करते.
- `encode_to(buf)` डेटा लिहून त्याची लांबी परत करते.
- `decode_verify(pkt)` लांबी, magic, आवृत्ती आणि CRC32 ची पडताळणी करते.

### `PunchCoordinator`

एका पंचिंग प्रक्रियेची संपूर्ण प्रक्रिया:

- `negotiate(signal, local, req_id)` `PunchProfile` ची देवाणघेवाण करते, `nonce` च्या मूल्यानुसार `GlareRole` निर्धारित करते आणि दूरवर्ती profile, निवडलेले धोरण तसेच भूमिका परत करते.
- `run_strategy(peer_key, role, ctx, strategy)` माघार, ब्लॅकलिस्ट आणि सममित पंचिंगच्या परस्पर-अपवर्जक लॉकच्या संरक्षणाखाली धोरण चालवते आणि `Vec<PunchedPath>` परत करते.

`resolve_glare` नियतात्मकपणे दोन्ही बाजूंनी एकाच वेळी प्रक्रिया सुरू केल्यास निर्णय घेते. `PunchBackoff` अपयशांच्या संख्येनुसार घातांकीय माघार घेते, `PunchBlacklist` सलग अपयशानंतर समोरच्या बाजूचा तात्पुरता बंदोबस्त करते आणि `SymPunchLock` यामुळे एका वेळी केवळ एक जड सममित पंचिंग प्रक्रिया चालते.

### अंतर्निहित धोरणे

- `ConePuncher`: उमेदवार पत्त्यांची देवाणघेवाण केल्यानंतर दोन्ही दिशांनी शोध संदेश पाठवते; हे Cone NAT साठी योग्य आहे.
- `SymPuncher`: `sym_to_cone()` Cone आणि सममित NAT यांच्या संयोजनासाठी, तर `both_easy_sym()` दोन्ही बाजू पूर्वानुमान करता येणाऱ्या सममित NAT असल्यास वापरले जाते; अंतर्गत ते `PortSpray` वापरून पूर्वानुमानित पोर्टच्या आसपास पोर्ट्सवर प्रयोग करते.
- `TcpPuncher`: एकाच स्थानिक पोर्टचा पुनर्वापर करून TCP मार्ग एकाच वेळी उघडते आणि कनेक्शनची पडताळणी करते.

ही सर्व `PunchStrategy` लागू करतात आणि `method`, `signal_range`, `initiate` तसेच `respond` प्रदान करतात; `PunchCoordinator` त्यांना कॉल करते.

### `PunchHost` आणि `PunchSignal`

`PunchHost` I/O आणि क्लॉकचे अप्रत्यक्षीकरण करते: बफर वाटप/पुनर्प्राप्ती, UDP बाइंडिंग, पोर्ट पूल बाइंडिंग, TCP समकालिक उघडणी, निद्रा, वर्तमान वेळ, रिफ्लेक्टेड पत्ता आणि TTL सेटिंग्स. वास्तविक अंमलबजावणी `mpath-hio` मधील `HioPunchHost` आणि `ObfsPunchHost` मध्ये, तर सिम्युलेटेड अंमलबजावणी `SimPunchHost` मध्ये आढळते.

`PunchSignal` केवळ `ControlMsg` पाठवणे आणि प्राप्त करणे अपेक्षित करते. `CtlPunchSignal` कोणताही `mpath_ctl::ControlChannel` सिग्नलिंग चॅनेलमध्ये रूपांतरित करू शकते.

### संबंधित crate

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT प्रकार आणि पायरी.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): नियंत्रण-संदेश आणि सिग्नलिंग चॅनेल.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): दुवा आणि पत्त्यांचे अप्रत्यक्षीकरण.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：वास्तविक socket होस्ट.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：निश्चित होस्ट आणि NAT सिम्युलेशन.
