# रनटाइम से स्वतंत्र NAT पंचिंग समन्वय

`mpath-punch` NAT के बाद दो पाथ खोलने का काम करता है: दोनों पक्षों के NAT प्रकार और उम्मीदवार पतों का आदान-प्रदान करता है, सीधे कनेक्शन, कोनिक, सिमेट्रिक या रिले रणनीति चुनता है, और खोज सफल होने पर सेशन को सीधे सौंपने योग्य लिंक हस्तांतरित करता है; जब UDP उपलब्ध न हो तो TCP सिमल्टेनियस ओपनिंग का भी उपयोग कर सकता है।

crate स्वयं socket और क्लॉक को नहीं छूता; सारा I/O `PunchHost` के ज़रिए और सारा सिग्नलिंग `PunchSignal` के ज़रिए इंजेक्ट किया जाता है, इसलिए यही रणनीति वास्तविक `hio` रनटाइम पर [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) में भी और नियतात्मक सिम्युलेटर [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) में भी चल सकती है।

## उपयोग और इंटरफ़ेस

```rust
//! दोनों पक्षों के NAT प्रकार के आधार पर पंचिंग रणनीति चुनने और पंचिंग खोज संदेशों को सत्यापित करने का प्रदर्शन।

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // कोनिक NAT, पूर्वानुमेय सिमेट्रिक NAT के लिए सिमेट्रिक पक्ष के पोर्ट का पूर्वानुमान उपयोग करता है
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // खोज पैकेट का आकार स्थिर रूप से 32 बाइट है, magic और CRC32 सत्यापन के साथ
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // विपक्षी पक्ष अपना nonce प्रयुक्त कर Pong का उत्तर देता है
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

पूर्ण कोड [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs) में देखें।

### रणनीति चयन

`select_punch_method(local, remote)` दोनों पक्षों के `NatType` को `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) में संक्षिप्त करता है, फिर निर्णय तालिका से `PunchMethod` प्राप्त करता है:

- `Direct`: दोनों पक्ष सार्वजनिक नेटवर्क पर हैं, सीधे कनेक्ट करें।
- `Cone`: किसी भी पक्ष का Open हो या दोनों Cone हों।
- `SymToCone`: Cone और सिमेट्रिक का संयोजन।
- `BothEasySym`: दोनों पक्ष पूर्वानुमेय स्ट्राइड वाले सिमेट्रिक NAT हैं।
- `TcpSimOpen`: जब UDP पाथ उपलब्ध न हो तो कॉलर स्वयं `TcpPuncher` का चयन करता है; निर्णय तालिका इसे नहीं लौटाती।
- `RelayOnly`: कोई भी पक्ष अज्ञात या हार्ड-सिमेट्रिक हो, तब केवल रिले का उपयोग।

### `PunchProfile` और उम्मीदवार पते

`PunchProfile` में `nat`, पूर्वानुमान स्ट्राइड `stride`, टकराव के निर्णय के लिए `nonce`, और अधिकतम `MAX_CANDIDATE_CNT` `Candidate` शामिल होते हैं। `Candidate` `LinkAddr`, प्राथमिकता और यह जानकारी प्रदर्शित करता है कि पता रिफ्लेक्टेड है या नहीं। यह `Encode` / `Decode` को लागू करता है और सीधे कंट्रोल संदेश के पेलोड में रखा जा सकता है।

### `PunchPacket`

स्थिर 32-बाइट खोज पैकेट में magic और संस्करण के बाद क्रमशः `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq` आते हैं, और अंत में 4 बाइट CRC32 होता है।

- `ping(session_token, sender_nonce, seq)` खोज संदेश उत्पन्न करता है।
- `pong(local_nonce)` उत्तर संदेश उत्पन्न करता है।
- `encode_to(buf)` लिखता है और लंबाई लौटाता है।
- `decode_verify(pkt)` लंबाई, magic, वर्शन और CRC32 का सत्यापन करता है।

### `PunchCoordinator`

एक पंचिंग का पूर्ण समन्वय प्रवाह:

- `negotiate(signal, local, req_id)` `PunchProfile` का आदान-प्रदान करता है, `nonce` के मान के आधार पर `GlareRole` निर्धारित करता है, और दूरस्थ profile, चयनित रणनीति तथा भूमिका लौटाता है।
- `run_strategy(peer_key, role, ctx, strategy)` बैकऑफ़, ब्लैकलिस्ट और सिमेट्रिक पंचिंग के mutual-exclusion lock के संरक्षण में रणनीति निष्पादित करता है, `Vec<PunchedPath>` लौटाता है।

`resolve_glare` नियतात्मक रूप से एक साथ निर्णय का सुलझाव है। `PunchBackoff` विफलताओं की संख्या के अनुसार घातांकीय बैकऑफ़ करता है, `PunchBlacklist` लगातार विफलताओं के बाद विपक्षी पक्ष को अस्थायी रूप से ब्लॉक करता है, और `SymPunchLock` सुनिश्चित करता है कि एक समय में केवल एक भारी सिमेट्रिक पंचिंग चले।

### अंतर्निहित रणनीतियाँ

- `ConePuncher`: उम्मीदवार पतों का आदान-प्रदान करने के बाद दोनों दिशाओं में खोज संदेश भेजता है, Cone NAT के लिए उपयुक्त।
- `SymPuncher`: `sym_to_cone()` Cone से सिमेट्रिक के लिए और `both_easy_sym()` दोनों पक्षों के पूर्वानुमेय सिमेट्रिक के लिए; आंतरिक रूप से `PortSpray` से पूर्वानुमानित पोर्ट के निकट स्प्रे करता है।
- `TcpPuncher`: एक ही स्थानीय पोर्ट का पुनर्वापर कर TCP सिमल्टेनियस ओपनिंग करता है और कनेक्शन का सत्यापन करता है।

ये सभी `PunchStrategy` को लागू करते हैं और `method`, `signal_range`, `initiate` तथा `respond` प्रदान करते हैं, जिन्हें `PunchCoordinator` कॉल करता है।

### `PunchHost` और `PunchSignal`

`PunchHost` I/O और क्लॉक को एब्स्ट्रैक्ट करता है: बफ़र आवंटन/मुक्ति, UDP बाइंडिंग, पोर्ट पूल बाइंडिंग, TCP सिमल्टेनियस ओपनिंग, स्लीप, वर्तमान समय, रिफ्लेक्टेड पता और TTL सेटिंग। वास्तविक कार्यान्वयन `mpath-hio` के `HioPunchHost` और `ObfsPunchHost` में, सिम्युलेटेड कार्यान्वयन `SimPunchHost` में।

`PunchSignal` केवल `ControlMsg` भेजने और प्राप्त करने की आवश्यकता रखता है। `CtlPunchSignal` किसी भी `mpath_ctl::ControlChannel` को सिग्नलिंग चैनल में अनुकूलित कर सकता है।

### संबंधित crate

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT प्रकार और स्ट्राइड।
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): कंट्रोल संदेश और सिग्नलिंग चैनल।
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): लिंक और पते का एब्स्ट्रैक्शन।
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：वास्तविक सॉकेट होस्ट।
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：नियतात्मक होस्ट और NAT सिमुलेशन।
