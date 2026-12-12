# दुई-स्ट्याक सार्वजनिक ठेखा र नेटवर्क टोपोलोजी प्रबोधन

`mpath-pubip` बहु-मार्ग NAT भेदनका लागि असंयुक्त दुई-स्ट्याक सार्वजनिक IPv4 / IPv6 प्रबोधन, बहु-स्रोत STUN व्यवहार वर्गीकरण, BitTorrent IPv6 Mainline DHT कूल स्टार्ट र क्रस-प्लेटफर्म डिस्कनेक्ट-रीकनेक्ट निगरानी प्रदान गर्छ।

यसले भौतिक नेटवर्क पोर्ट सार्वजनिक ठेखा, ओभरले नेटवर्क विर्चुअल ठेखा र लोकल नेटवर्क निजी ठेखा पृथक राख्छ: सार्वजनिक पत्ता खोज विभिन्न ASN भएका प्रदायकहरूले कानूनिक संख्याबल सहमति मतद्वारा हुन्छ, एकल नोडको झूटो डेटा रोक्न; ओभरले नेटवर्कले स्वतः Tailscale / WireGuard / ZeroTier पहिचान गर्छ र `docker`, `clash` र `198.18.0.0/15` लाई बाहिर राख्छ।

## प्रयोग र इन्टरफेस

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // पृष्ठभूमि सार्वजनिक ठेखा र सिस्टम नेटवर्क परिवर्तन निगरानी सेवा सुरु गर्नुहोस्
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // पहिलो दुई-स्ट्याक STUN र BT DHT प्रबोधनले कानूनिक संख्याबल सहमति प्राप्त गर्न पर्नुहोस्
    let snap = svc.wait_ready(Duration::from_secs(3)).await?;
    println!(
      "v4={:?} ({:?}) v6={:?} ({:?})",
      snap.v4, snap.nat_v4, snap.v6, snap.nat_v6
    );
    clear_default();
    OK
  })
}
```

### `PubIpService`

`hio` इभेन्ट लूपमा सञ्चालित हुने दुई-स्ट्याक प्रबोधन र हार्टबीट सेवा:

- IPv4 र IPv6 दुवैले समानांतर प्रबोधन गर्छन्; एक स्ट्याक उपलब्ध नभए पनि अर्कोमा बाधा पर्दैन;
- EWMA RTT र एक्सपोनेन्सियल कूलडाउनमा आधारित हेजिङ रेसर, प्रदायक-आधारित समूहमा मतदान (`ConsensusTally`);
- `PlatformNetMonitor` एकीकरण (Linux `AF_NETLINK`, macOS `PF_ROUTE` र क्रस-प्लेटफर्म पोइन्टिङ फलब्याक), नेटवर्क पोर्ट वा राउटिङमा परिवर्तनपछि डिबाउन्स विंडोमार्फत रिफ्रेश ट्रिगर हुन्छ।

### `DhtProber` र मिरर कूल स्टार्ट

[mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) मार्फत पहिले Alibaba, Tencent आदि DoH मा BitTorrent रूट नोडका AAAA रेकर्ड खोज्ने, र `"want": ["n4", "n6"]` भएको BEP 32 / BEP 42 अनुरोध पठाउने। आवश्यक परे Tsinghua TUNA, USTC मिररको Ubuntu आधिकारिक `.torrent` डाउनलोड गरेर IPv6 Tracker र BT `PORT` सन्देशद्वारा स्थानीय कम-लेटेन्सी DHT नेटवर्क कूल स्टार्ट गर्न सकिन्छ।

### स्न्यापसट पढ्न र क्रस-कोर प्रतिलिपि

`current` थ्रेड-लोकल, शून्य-असगन नवीनतम स्न्यापसट पढाइ प्रदान गर्छ।

`replica_channel()` SPSC च्यानल बनाउँछ; `add_replica_tx(tx)` सेन्डरलाई सेवासँग जोड्छ र तुरुन्तै वर्तमान स्न्यापसटको एक प्रतिलिपि पठाउँछ। `spawn_replica_listener(rx)` वर्कर कोरमा मिरर लिस्नर सुरु गर्छ, लक वा एटामिक चर बिना सार्वजनिक एण्डपాయిन्ट साझा गर्न सकिन्छ।

`trigger_refresh()` पृष्ठभूमिमा तुरुन्तै एक प्रबोधन सुरु गर्न अनुरोध गर्छ।

## फिचर स्विच

डिफल्ट रूपमा भारी निर्भरता सक्रिय हुँदैन, `bbb` र कोर `msync` ले त्यसैले TLS-रहित आकारमा रहन्छ:

- `doh`: RFC 8484 DoH रिजोलुसन, [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) र `hio` को TLS/अनुरोध स्ट्याक समावेश गर्छ;
- `dht`: BitTorrent Mainline DHT एन्कोडिङ/डिक
- `mirror`：IPv6 DHT मिरर कोल्ड स्टार्ट, `doh` र `dht` निहित;
- `netmon`: Linux `AF_NETLINK` / macOS `PF_ROUTE` मार्फत मूल नेटवर्क इभेन्ट मनिटरिङ, सक्षम नभए पोलिङमा फर्किन्छ;
- `full`: उपरका सबै।

STUN रिफ्लेक्सन, स्थानीय NIC स्कानिङ, कन्सेन्सस भोटिङ र कन्फिग्युरेसन प्रकार सधैं उपलब्ध रहन्छन्।
