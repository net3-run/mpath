# ड्युअल-स्टैक होल पंचिंग और मल्टीपाथ बूटस्ट्रैपिंग

`mpath-boot` मल्टीपाथ एप्लिकेशनों की कनेक्शन-स्थापना प्रक्रिया को एक स्वतंत्र बूटस्ट्रैप परत में अलग करता है: STUN रिफ्लेक्शन, पब्लिक नेटवर्क तथा ओवरले/इंट्रानेट के चार चैनलों पर समवर्ती होल पंचिंग, UDP रेसिंग, TCP साइमल्टेनियस ओपन, तथा नेटवर्क टूटने पर पोर्ट बदलकर रोमिंग, ताकि [msync](https://atomgit.com/net3/mpath/tree/main/msync) और [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) दोनों इसका साझा उपयोग कर सकें।

अंतर्निहित स्तर पर [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) और [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) का उपयोग किया जाता है।

क्लाइंट RFC 8305 के अनुसार समवर्ती फ़ॉलबैक करता है: UDP होल पंचिंग शुरू होने के 200 ms बाद सभी TCP उम्मीदवारों को एक साथ डायल किया जाता है, जो पहले सफल होता है वही जीतता है, और UDP अवरुद्ध होने पर पूरी होल-पंचिंग विंडो समाप्त होने की प्रतीक्षा नहीं की जाती। उम्मीदवार प्रोफ़ाइल बनाते समय पहले लोकल इंटरफ़ेस स्कैन किए जाते हैं, और सार्वजनिक या ULA IPv6 न होने पर v6 STUN छोड़ दिया जाता है।

## उपयोग और इंटरफ़ेस

```rust
//! साझा पोर्ट व्यू, ड्युअल-स्टैक उम्मीदवार प्रोफ़ाइल और प्लेनटेक्स्ट/ऑब्फस्केटेड कैरियर बनाने का प्रदर्शन।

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
    // साझा चार-लेन UDP पोर्टों तथा TCP लिसनिंग पोर्ट को समेकित करें
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // पीयर को दिखने वाले IP के आधार पर होल-पंचिंग उम्मीदवार प्रोफ़ाइल बनाएँ, और UDP/TCP पता सूचियाँ निकालें
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // बाद में कनेक्शन स्थापित करने के लिए उपयोग किए जाने वाले शून्य-कॉन्फ़िगरेशन प्लेनटेक्स्ट या ऑब्फस्केटेड कैरियर
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### ट्रांसपोर्ट कैरियर

- `PlainCarrier`: `HioLink` के प्लेनटेक्स्ट UDP/TCP ट्रांसपोर्ट का सीधे उपयोग करता है।
- `ObfsCarrier`: प्रत्येक UDP/TCP सबपाथ पर `ObfsLink` लागू करता है, ताकि साझा पोर्ट डीमल्टीप्लेक्सिंग के अनुरूप ढला जा सके।
- `AeadCarrier`: दिशात्मक AES-256-GCM कैरियर, जिसमें दोनों कुंजी शेड्यूल केवल एक बार विस्तारित किए जाते हैं और `Rc` के माध्यम से सभी होल-पंचिंग सॉकेटों के साथ साझा किए जाते हैं।

### पोर्ट पूल और उम्मीदवार प्रोफ़ाइल

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: पब्लिक और ओवरले नेटवर्क के v4/v6 समवर्ती चैनल बाइंड करते हैं तथा STUN रिफ्लेक्शन पूरा करते हैं।
- `SharedBootPool`: डेमन की STUN मैपिंग, लोकल NIC व्यू और लिसनिंग पोर्ट कैश करता है; `fetch_refresh` / `apply_refresh` लॉक-फ्री बैकग्राउंड इंक्रीमेंटल रिफ्रेश का समर्थन करते हैं।
- गेटवे पोर्ट मैपिंग: स्टार्टअप पर डिफ़ॉल्ट गेटवे का पता लगाया जाता है, RFC 6886 NAT-PMP / RFC 6887 PCP के अनुसार UDP/TCP लीज़ का अनुरोध किया जाता है, बैकग्राउंड में लीज़ अवधि के अनुसार नवीनीकरण किया जाता है और नष्ट होते समय उसे रिलीज़ कर दिया जाता है। प्रत्येक अनुरोध में छोटा टाइमआउट होता है, इसलिए गेटवे न होने या CI वातावरण में बूटस्ट्रैप अवरुद्ध नहीं होता।

### कनेक्शन स्थापना, मल्टीप्लेक्सिंग और रोमिंग

- `boot_client_p2p` / `boot_server_p2p`: एकल-सेशन पीयर-टू-पीयर ड्युअल-स्टैक कनेक्शन स्थापना और बैकग्राउंड होल-पंचिंग का हॉट कन्वर्जेंस।
- `boot_mux_client` / `mux_daemon_spray`: साझा डेमन पोर्ट पर बहु-सेशन ऑब्फस्केटेड कनेक्शन स्थापना, सिमेट्रिक NAT समन्वित स्प्रेइंग और TCP साइमल्टेनियस ओपन (`obfs_tcp_sim_open`)।
- `roam_obfs_udp`: नेटवर्क बदलने के बाद नए UDP पोर्ट से प्रोब करता है और मौजूदा मल्टीपाथ सेशन को माइग्रेट करता है।
