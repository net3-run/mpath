# रनटाइमसँग असम्बन्धित NAT खंडन समन्वय

`mpath-punch` ले NAT पछि दुई पथहरू जोड्ने काम गर्छ: दुवै पक्षका NAT प्रकार र उम्मेदवार ठेगानाहरू आदानप्रदान गर्छ, प्रत्यक्ष, शंकु, सममित वा मध्यस्थता नीति छनौट गर्छ, र जाँच सफल भएपछि सत्रलाई सिधै दिने लिङ्क हस्तान्तरण गर्छ; UDP उपलब्ध नभएको अवस्थामा TCP एकैसाथ खोल्ने विधामा पनि सर्न सकिन्छ।

क्रेट आफैंले सोकेट र घडी छुँदैन, सबै I/O `PunchHost` मार्फत हुन्छ, सबै सिग्नलिङ `PunchSignal` मार्फत समावेश हुन्छ, त्यसैले एउटै नीति वास्तविक `hio` रनटाइम [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) मा पनि चल्न सक्छ, निर्धारित सिमुलेटर [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) मा पनि।

## प्रयोग र इन्टरफेस

```rust
//! दुवै पक्षका NAT प्रकार अनुसार खंडन नीति छनौट गर्ने र खंडन जाँच सन्देश पुष्टि गर्ने प्रदर्शन।

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // शंकु NAT ले प्रक्षेपणीय सममित NAT को लागि सममित पक्ष पोर्ट प्रक्षेपण प्रयोग गर्छ
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // जाँच प्याकेट ३२ बाइट स्थिर, magic र CRC32 परीक्षणसहित
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // विपक्षी पक्षले आफ्नै nonce ले Pong जवाफ दिन्छ
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

सम्पूर्ण कोड [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs) मा हेर्नुहोस्।

### नीति छनौट

`select_punch_method(local, remote)` ले दुवै पक्षका `NatType` लाई `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) मा रूपान्तरण गर्छ, र निर्णय तालिकाबाट `PunchMethod` निकाल्छ:

- `Direct`: दुवै पक्ष सार्वजनिक नेटवर्कमा छन्, सिधै जोड्ने।
- `Cone`: कुनैपनि पक्ष खुला हो वा दुवै पक्ष शंकु हुन्।
- `SymToCone`: शंकु र सममित संयोजन।
- `BothEasySym`: दुवै पक्ष प्रक्षेपणीय चाल-दराको सममित NAT।
- `TcpSimOpen`: UDP पथ उपलब्ध नभएको अवस्थामा कलकर्ताले `TcpPuncher` छनौट गर्छ, निर्णय तालिकाबाट यो फिर्ता हुँदैन।
- `RelayOnly`: कुनैपनि पक्ष अज्ञात वा कठिन सममित, केवल मध्यस्थता मार्फत।

### `PunchProfile` र उम्मेदवार ठेगाना

`PunchProfile` मा `nat`, प्रक्षेपण चाल `stride`, टक्कर निर्णयका लागि `nonce`, र `MAX_CANDIDATE_CNT` सम्मका `Candidate` हुन्छन्। `Candidate` ले `LinkAddr`, प्राथमिकता र प्रतिबिम्ब ठेगाना हो कि होइन संयोजन गर्छ। `Encode` / `Decode` लागू गर्छ, सिधै नियन्त्रण सन्देश भारमा राख्न सकिन्छ।

### `PunchPacket`

स्थिर ३२ बाइट जाँच प्याकेट, magic र संस्करणपछि क्रमशः `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`, अन्तिम ४ बाइट CRC32 हुन्छ।

- `ping(session_token, sender_nonce, seq)` ले जाँच सिर्जना गर्छ।
- `pong(local_nonce)` ले जवाफ सिर्जना गर्छ।
- `encode_to(buf)` ले लेख्छ र लम्बाइ फिर्ता गर्छ।
- `decode_verify(pkt)` ले लम्बाइ, magic, संस्करण र CRC32 पुष्टि गर्छ।

### `PunchCoordinator`

एउटा खंडन समन्वयको सम्पूर्ण प्रक्रिया:

- `negotiate(signal, local, req_id)` ले `PunchProfile` आदानप्रदान गर्छ, `nonce` को मापदण्डबाट `GlareRole` निकाल्छ, र दूरस्थ profile, छनौट भएको विधि र भूमिका फिर्ता गर्छ।
- `run_strategy(peer_key, role, ctx, strategy)` ले पछाडि-सोचे, कालोसूची र सममित खंडन प्रतिस्थापन लकको सुरक्षामा नीति सञ्चालन गर्छ, `Vec<PunchedPath>` फिर्ता गर्छ।

`resolve_glare` ले निर्धारित रूपमा एकैसाथ सुरु गर्ने निर्णय गर्छ। `PunchBackoff` ले असफलता संख्या अनुसार घातीय पछाडि-सोचे गर्छ, `PunchBlacklist` ले क्रमिक असफलतापछि विपक्षीलाई अस्थायी रूपमा प्रतिबन्ध गर्छ, `SymPunchLock` ले एउटा समयमा केवल एक भारी सममित खंडन चल्ने हुन्छ।

### भनिमै समावेश नीतिहरू

- `ConePuncher`: उम्मेदवार ठेगाना आदानप्रदानपछि दुईदिशामा जाँच पठाउँछ, शंकु NAT को लागि उपयुक्त।
- `SymPuncher`: `sym_to_cone()` शंकु भन्दा सममितका लागि, `both_easy_sym()` दुवै प्रक्षेपणीय सममितका लागि; भित्र `PortSpray` प्रयोग गरेर प्रक्षेपित पोर्ट नजिकै छर्छ।
- `TcpPuncher`: एउटै स्थानीय पोर्ट पुनः प्रयोग गरेर TCP एकैसाथ खोल्ने र जोडन पुष्टि गर्छ।

यी सबैले `PunchStrategy` लागू गर्छन्, `method`, `signal_range`, `initiate` र `respond` प्रदान गर्छन्, `PunchCoordinator` ले चलाउँछ।

### `PunchHost` र `PunchSignal`

`PunchHost` ले I/O र घडी अमूर्त गर्छ: बफर आवंटन/फिर्ता, UDP बाइन्ड, पोर्ट पूल बाइन्ड, TCP एकैसाथ खोल्ने, सुत्ने, हालको समय, प्रतिबिम्ब ठेगाना र TTL सेट गर्छ। वास्तविक कार्यान्वयन `mpath-hio` को `HioPunchHost` र `ObfsPunchHost` मा छ, सिमुलेसन कार्यान्वयन `SimPunchHost` मा छ।

`PunchSignal` ले केवल `ControlMsg` पठाउने र प्राप्त गर्ने मात्र आवश्यक राख्छ। `CtlPunchSignal` ले कुनै पनि `mpath_ctl::ControlChannel` लाई सिग्नलिङ च्यानलमा रूपान्तरण गर्न सक्छ।

### सम्बन्धित क्रेटहरू

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT प्रकार र चाल।
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): नियन्त्रण सन्देश र सिग्नलिङ च्यानल।
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): लिङ्क र ठेगाना अमूर्तन।
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：वास्तविक socket होस्ट।
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：निर्धारक होस्ट र NAT सिमुलेशन।
