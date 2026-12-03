# बहु-मार्ग भरोसयोग्य डेटा अन्तरण प्रोटोकल

`MpSession` I/O-रहित बहु-मार्ग भरोसयोग्य अन्तरण अवस्था-यन्त्र हो: कलकर्ताले प्राप्त डेटाग्राम र `Instant` पास गर्छन्, र पठाउन सजिल डेटाग्राम निकाल्छन्। ह्यान्डसेक, प्रत्येक मार्गको स्वतन्त्र पैकेट-नम्बर स्थान, क्रस-मार्ग छनौटगत पुनःपुनरावृत्ति, स्ट्रीम शेड्युलिङ र कन्जेसननन नियन्त्रण — सबै अवस्था-यन्त्रभित्र पूरा हुन्छन्।

एउटै सत्रमा स्ट्रीम अनुसार `Control` / `Highspeed` / `Smooth` पठाउने च्यानल छनौट गर्न सकिन्छ; प्रत्येक मार्गमा उच्च-गति र समताव्य दुई कन्जेसननन नियन्त्रण च्यानल मन्तरीय छ; मार्ग थप्न, निष्क्रिय गर्न, स्थानमा हाभर्न र पुनःबाँधन गर्न सकिन्छ — बहु-नेटवर्क-इन्टरफेस, रम्बल र फेलओभरका लागि।

केन्द्रले असिङक्रोनस रनटाइममा निर्भर छैन। वायर-फर्मेट [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) पुनःप्रयोग गर्छ, कन्जेसननन एल्गोरिदम [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) पुनःप्रयोग गर्छ, असिङक्रोनस ड्राइभ [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) र [hio](https://atomgit.com/net3/hio) हेर्नुहोस्।

## प्रदर्शन

${ ./bench/overview.md }

## प्रयोग र इन्टरफेस

```rust
//! इन्-मेमोरी लुपब्याक क्युमा दुईटा रनटाइम-रहित `MpSession` प्यारर स्थापना गरी डेटा आदानप्रदान गर्ने देमो।

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // यो चक्रमा पठाउन सजिल डेटाग्राम निकाली, प्रति-प्याकेट विपक्षीलाई हस्तान्तरण
  let mut q = VecDeque::new();
  src.poll_transmit(now, &mut |_, buf| {
    q.push_back(buf.to_vec());
    buf.len()
  });
  while let Some(pkt) = q.pop_front() {
    if dst.path_cnt() == 0 && (dst.role() == Role::Server || dst.is_known_peer(src_addr)) {
      let _ = dst.add_path_with_caps(0, src_addr, LinkCaps::NONE, now);
    }
    let _ = dst.on_datagram(0, &pkt, now);
  }
}

fn main() -> aok::Result<()> {
  let mut now = Instant::now();
  let cli_addr = LinkAddr::loopback_v4(40001);
  let srv_addr = LinkAddr::loopback_v4(40002);

  // सर्भरले स्थानिय पोर्ट पूर्व-सेट गर्छ, क्लाइन्टले सक्रिय रूपमा सर्भर मार्ग थप्छ
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // आदानप्रदान ह्यान्डसेक, दुवै Active मा प्रवेश गर्दासम्म
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // उच्च-गति क्रमबद्ध स्ट्रीम खोली, लेखन र समापन
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // विपक्षी पुनर्गठन चलाएर, सम्पूर्ण चक लेउनुहोस्
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if let Some(chunk) = server.poll_chunk() {
      assert_eq!(chunk.data.as_ref(), b"hello mp");
      break;
    }
    now += Duration::from_millis(2);
  }

  client.close(CloseReason::Normal, now);
  pump(&mut client, &mut server, cli_addr, now);
  Ok(())
}
```

### `MpSession`

`new(role, cfg, local_port_li, now)` ले सत्र सृष्टि गर्छ; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` ले कनेक्शन अवस्था खोज्छन्।

डेटा इनपुट `on_datagram(path_id, &[u8], now)` र शून्य-कपि `on_datagram_bytes(path_id, Bytes, now)` हो, फर्काइने मान खपत गरिएको बाइट संख्या हो। डेटा आउटपुट `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` हो, वा `TxSink` को `poll_transmit_into` ले कलकर्ता बफर पूलमा स्थानमा लेखन गर्छ। `next_timer(now)` ले अर्को चलाउनुपर्ने क्षण फर्काउँछ।

स्ट्रीम इन्टरफेस: `open_stream(class, ordered)` ले स्ट्रीम सृष्टि गर्छ, `queue_send` / `queue_send_or_return` ले लेखन गर्छ, `finish_stream` ले पठाइ समापन गर्छ, `poll_chunk` ले `Chunk { stream, data, fin }` लेउँछ, `set_stream_class` ले सक्रिय स्ट्रीममा स्थानमा च्यानल स्विच गर्न सक्छ।

सत्र-स्तरी भरोसयोग्य-रहित डेटाग्राम `max_datagram_payload`, `queue_datagram` र `poll_datagram` ले प्रबन्धन गर्छ।

### मार्ग प्रबन्धन

`add_path` / `add_path_with_caps` / `add_path_with_meta` ले मार्ग थप्छ र मार्ग नम्बर फर्काउँछ। `add_path_with_meta` ले एड्रेस फेमिली अनुसार प्रारम्भिक MTU र प्रोब सीमा छनौट गर्छ: IPv4 1340 बाइटबाट सुरु, सीमा 1472; IPv6 1200 बाइटबाट सुरु, सीमा 1452; जसिन्ट फ्रेम संकेतले 8972 सम्म पुग्न सक्छ। `MAY_FRAGMENT` सहित माथिप्रति प्रोब छुट्सा; फ्र्यागमेन्टेसन-रहित समर्थित गर्दा `on_path_emsgsize` ले शून्य RTT मा माथि सीमा कटौती गर्छ, त्यसपछि तेरास र एरली-स्टप स्टेप अनुसार माथिप्रति प्रोब। साना प्याकेट सामान्य तर ठूला प्याकेट क्रमिक रूपमा हराउने गर्दा ब्ल्याकहोल हुन्छ, 1200 मा झरेपछि 3, 8, 15, 30 सेकेण्ड ब्याकअफमा पुनःप्रोब।

- `add_path_at` ले नयाँ लिंकले निष्क्रिय स्लट स्थानमा हाभर्न गर्छ, लिंक पैकेट-नम्बर अवस्था मन्तरीय रहन्छ।
- `retire_path` / `retire_stale_path` ले निर्दिष्ट वा दीर्घकालीन बिना-प्रतिवेदन मार्ग निष्क्रिय गर्छ, `free_path_slot_cnt` ले पुनःप्राप्त्ययोग्य स्लट खोज्छ।
- `rebind_path` ले एड्रेस परिवर्तनपछि विपक्षी पुनःबाँधन गर्छ, `find_rebind_path` ले पुनःबाँधनयोग्य मार्ग खोज्छ।
- `on_path_lost` ले मार्ग हराएको चिह्न लगाउँछ, `drain_path` ले इन-ट्रान्जिट प्याकेट खाली गरेपछि बन्द गर्छ।
- `register_peer_addr` / `is_known_peer` ले स्वीकार्य विपक्षी एड्रेस मन्तरीय गर्छ, `observed_addr` / `announce_observed_addr` ले NAT अवलोकन एड्रेस प्रबन्धन गर्छ।

### स्ट्रीम, कन्जेसननन र डेटाग्राम

`StreamClass` मा `Control` (सिग्निङ र क्याटेगरी), `Highspeed` (फ्रंटएन्ड ब्याच) र `Smooth` (बिहाइन्ड-द-सीन र कम-लीटेन्सी); शेड्युलिङ क्रम `Control > Highspeed > Smooth`, `Smooth` मा बर्स्ट-स्टार्वेशन न्यूनतम मन्तरीय। `set_congestion_mode(mode, now)` ले सबै भरोसयोग्य-रहित मार्गमा `mpath-cc` मोड स्विच गर्छ।

`PathState` `Probe`, `Active`, `Standby`, `Draining`, `Closed` हुन्छ, `is_live` ले त्रफै त्रान्स्फर बोक्न सकिन्छ भन्ने निर्धारण गर्छ। `CloseReason` सामान्य बन्द, टाइमआउट, व्यस्त, प्रोटोकल त्रुटि, अस्वीकार, भर्सन मेल नखाने र सत्र मेल नखाने बीच फरक गर्छ।

### अवलोकन

`stats()` ले `SessionStats` फर्काउँछ, अवस्था, सत्र नम्बर, मार्ग संख्या, सक्रिय मार्ग संख्या, विण्डो र इन-फ्लाइट बाइट, डेलिभरि रेट र पेसिङ रेट, न्यूनतम `srtt`, अधिकतम क्यु लीटेन्सी, सबैभन्दा खराब प्याकेट-लस दर, पुनःपुनरावृत्ति प्याकेट संख्या, रिसेभ बफर र सेन्ड क्यु समावेश।

`path_stat_into(&mut Vec<PathStat>)` ले प्रति-मार्ग स्न्यापसट भर्छ, फिल्डमा `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu` समावेश। `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` ले एकल खोज प्रदान गर्छन्।

### वायर-फर्मेट र FEC

`wire` म्यानुले ११ बाइट प्याकेट-हेडर, संयोज्य फ्रेम, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` र `PacketKind` जस्ता प्रकार निर्यात गर्छ, सत्रबाट स्वतन्त्र रूपमा डेटा प्याकेट निर्माण वा जाँच गर्न सकिन्छ।

`fec` म्यानुले `FecEncoder`, `FecDecoder` र `FecParityFrame` निर्यात गर्छ, सत्रबाहिर ग्रुप फोरवार्ड इररर-करेक्सन प्रदान गर्छ; `MpConfig` को `fec_group_len` र `fec_parity_cnt` ले सत्रभित्रको डिफाल्ट अनुपात नियन्त्रण गर्छ।

### सेटिङ

| फिल्ड                              | डिफाल्ट मान    | अर्थ                              |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | प्रारम्भिक र अधिकतम MTU           |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | सत्र विण्डो                       |
| `path_max`                         | 32             | मार्ग अधिकतम                      |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | लीटेन्सी र फ्रिक्युन्सी-कट एकेन   |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | कियुअलीभ र आइडल टाइमआउट           |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC ग्रुप र पारिटि प्याकेट संख्या |
| `cc`                               | डिफाल्ट        | मार्ग कन्जेसननन नियन्त्रण सेटिङ   |

## प्रदर्शन मूल्याङ्कन विवरण

${ ./bench/detail.md }
