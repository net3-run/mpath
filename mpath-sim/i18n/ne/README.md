# निश्चित नेटवर्क र NAT इम्युलेटर

`mpath-sim` ले मल्टिपाथ प्रोटोकलहरूलाई शुद्ध मेमोरीमा चलाउँछ: भर्चुअल क्लकले डिस्क्रिट इभेन्ट अघि बढाउँछ, ९-अवस्थाको NAT गेटवेले म्यापिङ र फिल्टरिङ निर्धारण गर्छ, लिङ्कले कन्फिगरेसनअनुसार ढिलाइ, प्याकेट हानि र गति सीमा लागू गर्छन्; एउटै कोडले मिनेटौँको WAN परिदृश्य मिलिसेकेन्डभित्र पूरा गरी पुनरुत्पादनयोग्य परिणाम दिन्छ।

यो वास्तविक नेटवर्क कार्डसँग बाँधिँदैन, एसिङ्क्रोनस रनटाइममा निर्भर हुँदैन; `SimWorld` मार्फत नोड, सकेट, लिङ्क र पन्चिङ होस्ट खुला गर्छ, जसले युनिट र रिग्रेसन परीक्षणलाई सिधै चलाउन मिल्छ।

## प्रयोग र इन्टरफेस

```rust
//! निश्चित भर्चुअल नेटवर्कमा ह्यान्डसेक पूरा गरी एउटा फ्लो पठाउने प्रदर्शन।

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // निश्चित सीडले प्याकेट हानि, जिटर र क्रमबद्धतालाई पूर्ण रूपमा पुनरुत्पादनयोग्य बनाउँछ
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

  // भर्चुअल सकेट बाइन्ड गरी सर्भरको सार्वजनिक ठेगाना लिनुहोस्
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // दुवै पक्षको ह्यान्डसेक पूरा नभएसम्म प्रत्येक पटक 2 ms भर्चुअल समय अघि बढाउनुहोस्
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

  // एउटा फ्लो पठाई विपरीत पक्षबाट पढ्नुहोस्, अन्त्यमा FIN सहित बन्द गर्नुहोस्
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
  println!("भर्चुअल समय {:?} मा {} बाइट प्राप्त", world.elapsed(), got.len());
  Ok(())
}
```

पूर्ण कोड [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs) मा हेर्नुहोस्।

### `SimWorld`

`SimWorld::new(seed)` ले क्लोनयोग्य विश्व ह्यान्डल सिर्जना गर्छ; एउटै सीड र सञ्चालन क्रमले एउटै परिणाम दिन्छ।

- `add_node` / `add_node_with_nat`: नोड र NAT व्यवहार थपेर नोड ID फिर्ता गर्छ।
- `bind_socket` / `bind_socket_with_mtu`: नोडमा भर्चुअल UDP वा TCP सकेट बाइन्ड गर्छ।
- `node_pub_addr`: NAT म्यापिङपछिको नोडको सार्वजनिक ठेगाना प्राप्त गर्छ।
- `set_node_profile` / `set_socket_profile`: लिङ्क प्यारामिटर प्रतिस्थापन गर्छ।
- `set_blackout` / `set_socket_blackout`: लिङ्क विच्छेदन सिमुलेट गर्छ।
- `rebind_nat`: नोडको सार्वजनिक IP परिवर्तन गरी रोमिङ परिदृश्य ढाक्छ।
- `node_stat`: सञ्चित प्रेषण–प्राप्ति, प्याकेट हानि र ECN गणना पढ्छ।
- `now` / `elapsed` / `advance_by` / `step`: भर्चुअल समय अघि बढाउँछ।
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: प्याकेट क्याप्चर र प्याकेट-स्तरीय हेडर ट्रेस।

### `LinkProfile`

एकतर्फी लिङ्कका भौतिक र अपरेटर विशेषता वर्णन गर्छ; डिफल्ट मान 20 ms को स्वच्छ लिङ्कको हुन्छ:

- `prop_delay`, `jitter`: प्रसारण ढिलाइ र समान जिटर।
- `bw_bps`, `queue_byte_cap`: DropTail बटलनेक ब्यान्डविड्थ र कतारको अधिकतम सीमा।
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: एक- वा द्वि-दरको टोकन बकेट; प्याकेट हटाउन वा ECN मार्क गर्न सकिन्छ।
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: स्वतन्त्र प्याकेट हानि र Gilbert-Elliott बर्स्ट हानि।
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: क्रमबिग्रे र हेभी-टेल ढिलाइका चरम मानहरू।
- `ack_compress_span`: साना ACK लाई समेकित गर्ने दायरा।
- `blackout`, `block_udp`, `mtu`: लिङ्क विच्छेदन, केवल UDP अवरोध, पाथ MTU ब्ल्याकहोल।
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel सक्रिय कतार व्यवस्थापन।
- `tcp_rto`: विश्वसनीय TCP क्यारियरमा प्याकेट हानिपछिको पुनःप्रेषण प्रतीक्षा।

`SimLinkStat` ले प्रत्येक दिशाको प्रेषण–प्राप्ति बाइट/प्याकेट सङ्ख्या, साथै यादृच्छिक, कतार, टोकन बकेट, NAT, MTU, CoDel, ब्ल्याकहोलजस्ता हानिका कारण, ECN मार्क र TCP पुनःप्रेषण गणना सङ्कलन गर्छ।

### `SimNat`

`SimNat` ले `NatType` अनुसार राउट गर्ने वास्तविक अवस्थाको गेटवे हो: कोनिकल NAT का लागि एन्डपोइन्ट-स्वतन्त्र म्यापिङ कायम राख्छ, सममित NAT का लागि गन्तव्य टपलअनुसार पोर्ट आवंटन गर्छ, र क्रमशः एन्डपोइन्ट-स्वतन्त्र, ठेगाना-सम्बन्धित, पोर्ट-सम्बन्धित इनबाउन्ड फिल्टरिङ कार्यान्वयन गर्छ। `with_port_range` ले म्यापिङ पोर्ट स्पेस साँघुरो वा फराकिलो बनाउन सक्छ, कठोर सममित परिदृश्य सिर्जनाका लागि।

### सत्र चलाउने

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: एउटा सत्रयुगको प्रेषण–प्राप्ति र टाइमर अघि बढाउँछ।
- `drive_flow_li(world, flow_li, step)`: एउटै बटलनेक नोड साझा गर्ने धेरै `SimFlow` समूहलाई एकैसाथ अघि बढाउँछ।
- `run_pair(world, future_a, future_b, max_sim_dur)`: भर्चुअल समयमा दुई future लाई समानान्तर रूपमा पोल गर्छ; पन्चिङजस्ता एसिङ्क्रोनस प्रक्रियाका लागि उपयुक्त।

### पन्चिङ र रिले

`world.host(node_id)` ले `SimPunchHost` फिर्ता गर्छ, जसले `mpath_punch::PunchHost` कार्यान्वयन गरी वास्तविक पन्चिङ रणनीतिलाई सिमुलेटेड नोडमा चलाउन दिन्छ। `SimControlPair::new(world, ep_a, ep_b, one_way)` ले प्रसारण ढिलाइसहितको नियन्त्रण च्यानलको युग्म सिर्जना गर्छ र `ControlChannel` तथा `PunchSignal` दुवै कार्यान्वयन गर्छ।

`RelayLink::new(inner, relay_addr, peer_addr, channel)` ले कुनै पनि लिङ्कमा 4 बाइटको `ChannelData` हेडर थपेर च्यानलअनुसार रिले ट्राफिक मल्टिप्लेक्स गर्छ; `RelayQueue::push_drop_oldest` र `PushOutcome` ले सीमित कतार तथा हटाउने नीति उपलब्ध गराउँछन्, `ChannelDataHdr` ले हेडर एन्कोडिङ–डिकोडिङ सम्हाल्छ।

### प्याकेट क्याप्चर र ट्रेस

`PcapWriter` ले libpcap प्रारूपमा लेख्न सक्छ, Wireshark मा जाँच्न सजिलो; `SimPacketTrace` ले पठाइएका प्रत्येक सन्देशको नोड, प्याकेट प्रकार, क्रमसङ्ख्या र लम्बाइ दर्ज गर्छ, ओभरहेड र FEC अनुपात जाँच्नका लागि।

### सम्बन्धित crate

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：परीक्षण गरिने sans-I/O सत्र।
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：लिंक र बफरको एब्स्ट्र्याक्सन।
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT प्रकार परिभाषा।
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：सिमुलेटेड होस्टमा पन्चिङ रणनीति चलाउने।
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：यही सत्रको वास्तविक रनटाइममा कार्यान्वयन।
