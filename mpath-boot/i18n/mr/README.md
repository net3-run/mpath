# ड्युअल-स्टॅक होल पंचिंग आणि मल्टिपाथ बूटस्ट्रॅपिंग

`mpath-boot` मल्टिपाथ अनुप्रयोगांची कनेक्शन-स्थापना प्रक्रिया स्वतंत्र बूटस्ट्रॅप स्तरात वेगळी करतो: STUN रिफ्लेक्शन, सार्वजनिक नेटवर्क आणि ओव्हरले/अंतर्गत नेटवर्कवरील चार-चॅनल समवर्ती होल पंचिंग, UDP रेसिंग, TCP सायमल्टेनियस ओपन आणि नेटवर्क तुटल्यावर पोर्ट बदलून रोमिंग; हा स्तर [msync](https://atomgit.com/net3/mpath/tree/main/msync) आणि [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) साठी सामायिक आहे.

अंतर्निहित स्तरावर [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) आणि [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) वापरले जातात.

क्लायंट RFC 8305 नुसार समवर्ती फॉलबॅक करतो: UDP होल पंचिंग सुरू झाल्यानंतर 200 ms नी सर्व TCP उमेदवारांना एकाच वेळी डायल करतो; जो आधी यशस्वी होईल तो निवडला जातो आणि UDP अवरोधित झाल्यास संपूर्ण होल पंचिंग विंडो संपेपर्यंत थांबावे लागत नाही. उमेदवार प्रोफाइल आधी यंत्रावरील इंटरफेस स्कॅन करते; सार्वजनिक किंवा ULA IPv6 पत्ता नसल्यास v6 STUN वगळले जाते.

## वापर आणि इंटरफेस

```rust
//! सामायिक पोर्ट दृश्य, ड्युअल-स्टॅक उमेदवार प्रोफाइल आणि साध्या-मजकूर/अस्पष्टीकृत वाहक तयार करण्याचे प्रात्यक्षिक.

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
    // सामायिक चार-लेन UDP पोर्ट्स आणि TCP लिसनिंग पोर्ट एकत्र करणे
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // समकक्षाला दिसणाऱ्या IP साठी होल पंचिंग उमेदवार प्रोफाइल तयार करणे आणि UDP/TCP पत्ता याद्या काढणे
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // पुढील कनेक्शनसाठी निवडता येणारा झिरो-कॉन्फिगरेशन साध्या-मजकूर किंवा अस्पष्टीकृत वाहक
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### ट्रान्सपोर्ट वाहके

- `PlainCarrier`: `HioLink` चा साध्या-मजकूर UDP/TCP ट्रान्सपोर्ट थेट वापरतो.
- `ObfsCarrier`: प्रत्येक UDP/TCP उपमार्गावर `ObfsLink` लागू करतो आणि सामायिक पोर्ट डीमल्टिप्लेक्सिंगशी सुसंगत करतो.
- `AeadCarrier`: दिशानिहाय AES-256-GCM वाहक; दोन्ही की शेड्यूल्स फक्त एकदाच विस्तारित केले जातात आणि `Rc` मार्फत सर्व होल पंचिंग सॉकेट्समध्ये सामायिक केले जातात.

### पोर्ट पूल आणि उमेदवार प्रोफाइल

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: सार्वजनिक आणि ओव्हरले नेटवर्कसाठी v4/v6 समवर्ती चॅनल बाइंड करतात आणि STUN रिफ्लेक्शन पूर्ण करतात.
- `SharedBootPool`: डिमनची STUN मॅपिंग्ज, स्थानिक NIC दृश्य आणि लिसनिंग पोर्ट्स कॅश करतो; `fetch_refresh` / `apply_refresh` लॉक-रहित पार्श्वभूमी इंक्रिमेंटल रीफ्रेशला आधार देतात.
- गेटवे पोर्ट मॅपिंग: सुरुवातीच डीफॉल्ट गेटवेचा शोध घेतो, RFC 6886 NAT-PMP / RFC 6887 PCP नुसार UDP/TCP लीजची विनंती करतो, पार्श्वभूमीत लीजच्या कालावधीनुसार नूतनीकरण करतो आणि ऑब्जेक्ट नष्ट होताना ते मुक्त करतो. प्रत्येक विनंतीस अल्प टाइमआउट असतो; गेटवे नसल्यास किंवा CI वातावरणातही बूटस्ट्रॅप अडवला जात नाही.

### कनेक्शन स्थापना, मल्टिप्लेक्सिंग आणि रोमिंग

- `boot_client_p2p` / `boot_server_p2p`: एकल-सत्र पीयर-टू-पीयर ड्युअल-स्टॅक कनेक्शन स्थापना आणि पार्श्वभूमीतील होल पंचिंग वॉर्म अ‍ॅग्रिगेशन.
- `boot_mux_client` / `mux_daemon_spray`: सामायिक डिमन पोर्टवर बहु-सत्र अस्पष्टीकृत कनेक्शन स्थापना, सममित NAT साठी सहकार्यात्मक स्प्रे आणि TCP सायमल्टेनियस ओपन (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: नेटवर्क बदलल्यानंतर नव्या UDP पोर्टद्वारे प्रोब करते आणि विद्यमान मल्टिपाथ सत्र स्थलांतरित करते.
