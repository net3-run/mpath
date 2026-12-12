# नियतात्मक नेटवर्क और NAT एम्युलेटर

`mpath-sim` मल्टीपाथ प्रोटोकॉल को पूरी तरह मेमोरी में चलाता है: वर्चुअल क्लॉक डिस्क्रीट इवेंट्स को आगे बढ़ाती है, 9-स्टेट NAT गेटवे मैपिंग और फ़िल्टरिंग तय करता है, और लिंक कॉन्फ़िगरेशन के अनुसार लेटेंसी, पैकेट लॉस और स्पीड लिमिट लागू करता है। यही कोड मिलीसेकंड में मिनट-स्तर के WAN परिदृश्यों को चला सकता है और परिणाम पूरी तरह दोहराने योग्य होते हैं।

यह किसी वास्तविक नेटवर्क इंटरफ़ेस से नहीं जुड़ता और न ही एसिंक्रोनस रनटाइम पर निर्भर करता है। `SimWorld` के ज़रिए नोड, सॉकेट, लिंक और पंचिंग होस्ट उपलब्ध कराता है, ताकि यूनिट टेस्ट और रिग्रेशन केस उन्हें सीधे चला सकें।

## उपयोग और इंटरफ़ेस

```rust
//! नियतात्मक वर्चुअल नेटवर्क में हैंडशेक पूरा करके एक फ़्लो भेजने का उदाहरण।

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // फ़िक्स्ड सीड से पैकेट लॉस, जिटर और टाइमिंग पूरी तरह दोहराने योग्य हो जाते हैं
  let world = SimWorld::new(0x2026_1201);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(40),
    ..Default::default()
  };
  let cli_node = world.add_node(NatType::FullCone, Ipv4Addr::new(198, 51, 100, 1), profile);
  let srv_node = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 2),
    profile,
  );

  // वर्चुअल सॉकेट बाइंड करें और सर्वर का पब्लिक एड्रेस प्राप्त करें
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // हर बार वर्चुअल समय को 2 ms आगे बढ़ाएँ, जब तक दोनों पक्षों का हैंडशेक पूरा न हो जाए
  let step = Duration::from_millis(2);
  while !cli.is_active() || !srv.is_active() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("handshake timeout").into());
    }
  }

  // एक फ़्लो भेजें और दूसरे छोर पर उसे पढ़ें, अंत में FIN के साथ समाप्त करें
  let stream = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(stream, Bytes::from_static(b"hello mpath-sim"))?;
  cli.finish_stream(stream)?;

  let mut got = Vec::new();
  while got.is_empty() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    while let Some(chunk) = srv.poll_chunk() {
      got.extend_from_slice(&chunk.data);
    }
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("transfer timeout").into());
    }
  }
  println!("वर्चुअल समय {:?} पर {} बाइट प्राप्त हुए", world.elapsed(), got.len());
  Ok(())
}
```

पूरा कोड [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs) में है।

### `SimWorld`

`SimWorld::new(seed)` एक क्लोन करने योग्य वर्ल्ड हैंडल बनाता है; समान सीड और ऑपरेशन क्रम से समान परिणाम मिलते हैं।

- `add_node` / `add_node_with_nat`: नोड और उसका NAT व्यवहार जोड़ते हैं, फिर नोड ID लौटाते हैं।
- `bind_socket` / `bind_socket_with_mtu`: नोड पर वर्चुअल UDP या TCP सॉकेट बाइंड करते हैं।
- `node_pub_addr`: NAT मैपिंग के बाद नोड का पब्लिक एड्रेस लेते हैं।
- `set_node_profile` / `set_socket_profile`: लिंक पैरामीटर बदलते हैं।
- `set_blackout` / `set_socket_blackout`: लिंक आउटेज का अनुकरण करते हैं।
- `rebind_nat`: नोड का पब्लिक IP बदलते हैं, जिससे रोमिंग परिदृश्य बनाए जा सकते हैं।
- `node_stat`: कुल भेजे/प्राप्त किए गए डेटा, पैकेट लॉस और ECN काउंट पढ़ते हैं।
- `now` / `elapsed` / `advance_by` / `step`: वर्चुअल समय को आगे बढ़ाते हैं।
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: पैकेट कैप्चर और प्रत्येक पैकेट हेडर का ट्रेस लेते हैं।

### `LinkProfile`

एक यूनीडायरेक्शनल लिंक की भौतिक और ऑपरेटर-संबंधी विशेषताओं का वर्णन करता है; डिफ़ॉल्ट मान 20 ms का क्लीन लिंक है:

- `prop_delay`, `jitter`: प्रोपैगेशन लेटेंसी और यूनिफ़ॉर्म जिटर।
- `bw_bps`, `queue_byte_cap`: DropTail बॉटलनेक बैंडविड्थ और क्यू की अधिकतम क्षमता।
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: सिंगल- या डुअल-रेट टोकन बकेट, जो पैकेट ड्रॉप या ECN मार्क कर सकता है।
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: स्वतंत्र पैकेट लॉस और Gilbert-Elliott बर्स्ट लॉस।
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: रीऑर्डरिंग और हैवी-टेल लेटेंसी स्पाइक।
- `ack_compress_span`: छोटे ACK को मर्ज करता है।
- `blackout`, `block_udp`, `mtu`: लिंक आउटेज, केवल UDP ब्लॉक और पाथ MTU ब्लैक होल।
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel एक्टिव क्यू मैनेजमेंट।
- `tcp_rto`: विश्वसनीय TCP कैरियर के पैकेट खो जाने के बाद रीट्रांसमिशन का प्रतीक्षा समय।

`SimLinkStat` प्रत्येक दिशा में भेजे/प्राप्त किए गए बाइट और पैकेट की संख्या के साथ-साथ रैंडम, क्यू, टोकन बकेट, NAT, MTU, CoDel और ब्लैक होल जैसे पैकेट लॉस कारणों, ECN मार्क और TCP रीट्रांसमिशन काउंट का सारांश देता है।

### `SimNat`

`SimNat`, `NatType` के अनुसार रूटिंग करने वाला एक वास्तविक-स्टेट गेटवे है: कोनिकल NAT के लिए एंडपॉइंट-असंबद्ध मैपिंग बनाए रखता है, सिमेट्रिक NAT के लिए डेस्टिनेशन टुपल के अनुसार पोर्ट आवंटित करता है, और क्रमशः एंडपॉइंट-असंबद्ध, एड्रेस-संबद्ध और पोर्ट-संबद्ध इनकमिंग फ़िल्टरिंग लागू करता है। `with_port_range` मैपिंग पोर्ट स्पेस को संकीर्ण या व्यापक बना सकता है, जिससे हार्ड-सिमेट्रिक परिदृश्य तैयार किए जा सकते हैं।

### सेशन चलाना

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: सेशन के जोड़े के इनबाउंड-आउटबाउंड ट्रैफ़िक और टाइमर को आगे बढ़ाता है।
- `drive_flow_li(world, flow_li, step)`: एक ही बॉटलनेक नोड साझा करने वाले कई `SimFlow` समूहों को एक साथ आगे बढ़ाता है।
- `run_pair(world, future_a, future_b, max_sim_dur)`: वर्चुअल समय पर दो future को समानांतर पोल करता है; यह पंचिंग जैसे एसिंक्रोनस प्रोसेस के लिए उपयुक्त है।

### पंचिंग और रिले

`world.host(node_id)` एक `SimPunchHost` लौटाता है, जो `mpath_punch::PunchHost` को लागू करता है और वास्तविक पंचिंग रणनीतियों को सिमुलेटेड नोड पर चलाने देता है। `SimControlPair::new(world, ep_a, ep_b, one_way)` प्रोपैगेशन लेटेंसी वाले कंट्रोल चैनल का एक जोड़ा बनाता है, जो `ControlChannel` और `PunchSignal` दोनों को लागू करता है।

`RelayLink::new(inner, relay_addr, peer_addr, channel)` किसी भी लिंक में 4-बाइट `ChannelData` हेडर जोड़ता है और चैनल के आधार पर रिले ट्रैफ़िक को मल्टीप्लेक्स करता है; `RelayQueue::push_drop_oldest` और `PushOutcome` बाउंडेड क्यू और ड्रॉप स्ट्रैटेजी प्रदान करते हैं, जबकि `ChannelDataHdr` हेडर को एनकोड और डिकोड करता है।

### पैकेट कैप्चर और ट्रेस

`PcapWriter` libpcap फ़ॉर्मेट में डेटा लिख सकता है, जिससे Wireshark के ज़रिए जाँच करना आसान हो जाता है; `SimPacketTrace` भेजे गए प्रत्येक पैकेट के नोड, पैकेट प्रकार, सीक्वेंस नंबर और लंबाई को रिकॉर्ड करता है, ताकि ओवरहेड और FEC अनुपात की पुष्टि की जा सके।

### संबंधित crate

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：परीक्षण के अधीन sans-I/O सत्र।
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：लिंक और बफ़र का एब्सट्रैक्शन।
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT प्रकार परिभाषाएँ।
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：सिम्युलेटेड होस्ट पर पंचिंग रणनीति चलाना।
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：वास्तविक रनटाइम पर एक ही सत्र का कार्यान्वयन।
