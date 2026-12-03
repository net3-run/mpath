# दुई-स्ट्याक पंचिङ र बहु-पथ बूटस्ट्रापिङ

`mpath-boot` ले मल्टी-पथ एप्लिकेसनको कनेक्सन बन्ने प्रक्रियालाई स्वतन्त्र बूटस्ट्राप स्तरमा छुट्याएर राख्छ: STUN रिफ्लेक्सन, सार्वजनिक र ओभरले/इन्टर्नल नेटवर्कका चार च्यानलमा समानान्तर पंचिङ, UDP रेसिङ, TCP सिम्युलटेनियस ओपन र नेटवर्क विच्छेदनपछि पोर्ट सार्ने रोएइङ, जुन [msync](https://atomgit.com/net3/mpath/tree/main/msync) र [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) दुवैले साझा गर्छन्।

आधारतल [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) र [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) प्रयोग हुन्छ।

क्लाइन्टले RFC 8305 अनुसार समानान्तर फलब्याक गर्छ: UDP पंचिङ २०० मि.से. पछि सबै TCP उम्मेदवार एकैसाथ कल गर्छ, जसले पहिले सफल हुन्छ उसै जित्छ; UDP अवरुद्ध भएमा पूरा पंचिङ विन्डो पर्ख्दैन। उम्मेदवार प्रोफाइलले पहिले स्थानीय इन्टरफेस स्क्यान गर्छ, सार्वजनिक वा ULA IPv6 नभएको अवस्थामा v6 STUN छोडिन्छ।

## प्रयोग र इन्टरफेस

```rust
//! साझा पोर्ट भ्यू, दुई-स्ट्याक उम्मेदवार प्रोफाइल र साफ/ओबफ्स क्यारियर निर्माणको देमो।

use std::net::{IpAddr, Ipv4Addr};

use hio::Runtime;
use mpath_boot::{
  BootPortSpec, CLIENT_GLARE_NONCE, ObfsCarrier, PlainCarrier, SharedBootPool, extract_tcp_addr_li,
  extract_udp_addr_li,
};
use mpath_obfs::ObfsKey;

fn main() -> aok::Result<()> {
  let rt = Runtime::new()?;
  rt.block_on(async {
    // साझा चार-ट्र्याक UDP पोर्ट र TCP लिसेनिङ पोर्ट सारांश
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // विपरीत तर्फ देखिने IP को लागि पंचिङ उम्मेदवार प्रोफाइल बनाउन र UDP/TCP ठेगाना सूची निकाल्न
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // पछिको कनेक्सन रोजाइको लागि जिराकनफिग साफ वा ओबफ्स क्यारियर
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### प्रसारण क्यारियर

- `PlainCarrier`: `HioLink` को साफ UDP/TCP प्रसारण प्रयोग गर्छ।
- `ObfsCarrier`: कोहीपनि UDP/TCP उप-पथका लागि `ObfsLink` लागू गर्छ, साझा पोर्ट डि-मल्टिप्लेक्सिङ सँग मिल्दोजुल्दो।
- `AeadCarrier`: दिशात्मक AES-256-GCM क्यारियर, दुई सेट कि-जडुले एउटापटक मात्र विस्तार हुन्छ र `Rc` ले सबै पंचिङ सकेटलाई साझा गर्छ।

### पोर्ट पूल र उम्मेदवार प्रोफाइल

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: सार्वजनिक र ओभरले नेटवर्कका v4/v6 समानान्तर च्यानल बाइन्ड गर्छ र STUN रिफ्लेक्सन पूरा गर्छ।
- `SharedBootPool`: डेमनको STUN मैपिङ, स्थानीय नेटवर्क इन्टरफेस भ्यू र लिसेनिङ पोर्ट क्यास गर्छ; `fetch_refresh` / `apply_refresh` लकविहीन पृष्ठभूमी बृद्धि रिफ्रेशको समर्थन गर्छ।
- गेटवे पोर्ट मैपिङ: सुरुकै अवस्थामा डिफाल्ट गेटवे डिटेक्ट गर्छ, RFC 6886 NAT-PMP / RFC 6887 PCP अनुसार UDP/TCP लीज माग गर्छ, पृष्ठभूमिमा लीज अवधि अनुसार नवीकरण गर्छ र विनाश गर्दा छुट्याउँछ। प्रत्येक अनुरोधमा छोटो टाइमआउट, गेटवे नभए वा CI वातावरणमा बूटस्ट्राप ब्लक हुँदैन।

### कनेक्सन, पुनर्प्रयोग र रोएइङ

- `boot_client_p2p` / `boot_server_p2p`: एकल सेशन प्युटू-प्युट्टी-टु-प्युट्टी दुई-स्ट्याक कनेक्सन र पृष्ठभूमी पंचिङ उष्म एग्रिगेसन।
- `boot_mux_client` / `mux_daemon_spray`: साझा डेमन पोर्टमा बहु-सेशन ओबफ्स कनेक्सन, सममिति NAT सहकार्य स्प्रेय र TCP सिम्युलटेनियस ओपन (`obfs_tcp_sim_open`)।
- `roam_obfs_udp`: नेटवर्क सार्नुपछि नयाँ UDP पोर्टले प्रयोग गरी मौजूदा मल्टी-पथ सेशन सार्छ।
