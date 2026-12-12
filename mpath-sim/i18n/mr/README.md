# निश्चिततावादी नेटवर्क व NAT सिम्युलेटर

`mpath-sim` हे बहुमार्ग प्रोटोकॉल पूर्णपणे मेमरीमध्ये चालवते: आभासी घड्याळ विविक्त घटना पुढे नेते, 9-अवस्थेचा NAT गेटवे मॅपिंग व फिल्टरिंग ठरवतो, क्रेन्स सेटिंगनुसार विलंब, पॅकेट-हानी व गतीमर्यादा घालतात, व सम कोड काही मिलिसेकंदामध्ये मिनिटे-स्तराचे WAN दृश्य पूर्ण करू शकतो ज्याचे निकाल पुनरुत्पादक असतात.

ते वास्तविक नेटकार्डशी बद्ध नसते, अॅसिंक्रोनस रनटाइमवर अवलंबूनही राहत नाही; `SimWorld` द्वारे नोड, सॉकेट, क्रेन व पंचिंग होस्ट उपलब्ध करून देते, ज्यामुळे युनिट टेस्ट व रिग्रेशन केसेस थेट चालवता येतात.

## वापर व इंटरफेस

```rust
//! निश्चिततावादी आभासी नेटवर्कमध्ये हँडशेक पूर्ण करून एक फ्लो पाठवण्याचे प्रदर्शन.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // स्थिर सीडमुळे पॅकेट-हानी, जिटर व टाइमिंग पूर्णपणे पुनरुत्पादक होतात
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

  // आभासी सॉकेट बाइंड करा व सर्व्हरचा सार्वजनिक पत्ता घ्या
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // प्रत्येक वेळी 2 ms आभासी वेळ पुढे ने, दोन्ही बाजूंचा हँडशेक पूर्ण होईपर्यंत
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

  // एक फ्लो पाठवा, दुसऱ्या बाजूने वाचा, शेवटी FIN सह समाप्त करा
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
  println!("आभासी वेळ {:?} मध्ये {} बाइट्स मिळाले", world.elapsed(), got.len());
  Ok(())
}
```

पूर्ण कोड [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs) पहा.

### `SimWorld`

`SimWorld::new(seed)` क्लोन होणारे वर्ल्ड हँडल तयार करते; समान सीड व क्रिया-अनुक्रमामुळे समान निकाल मिळतो.

- `add_node` / `add_node_with_nat`: नोड व त्याचे NAT वर्तन जोडा; नोड ID परत करते.
- `bind_socket` / `bind_socket_with_mtu`: नोडवर आभासी UDP किंवा TCP सॉकेट बाइंड करा.
- `node_pub_addr`: NAT मॅपिंगनंतर नोडचा सार्वजनिक पत्ता घ्या.
- `set_node_profile` / `set_socket_profile`: क्रेन-परामिटर बदला.
- `set_blackout` / `set_socket_blackout`: क्रेन-व्यत्ययाचे अनुकरण करा.
- `rebind_nat`: नोडचा सार्वजनिक IP बदला, रोमिंग स्थिती आवरणासाठी.
- `node_stat`: संचित पाठवणी-प्राप्ती, पॅकेट-हानी व ECN गणना वाचा.
- `now` / `elapsed` / `advance_by` / `step`: आभासी वेळ पुढे ने.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: पॅकेट-कॅप्चर व प्रत्येक पॅकेटचे हेडर-ट्रेस.

### `LinkProfile`

एकतर्फी क्रेनच्या भौतिक व ऑपरेटर-वैशिष्ट्ये वर्णन करते; डीफॉल्ट मूल्ये म्हणजे 20 ms ची स्वच्छ क्रेन:

- `prop_delay`, `jitter`: प्रसार-विलंब व एकसमान जिटर.
- `bw_bps`, `queue_byte_cap`: DropTail बॉटलनेक बँडविड्थ व क्यू-मर्यादा.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: एकदर किंवा द्विदर टोकन-बकेट; पॅकेट-हानी किंवा ECN-मार्किंग शक्य.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: स्वतंत्र पॅकेट-हानी व Gilbert-Elliott आलेख पॅकेट-हानी.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: अनुक्रम-विकृतता व हेवी-टेल विलंब-शिखर.
- `ack_compress_span`: लहान ACK एकत्रीकरण.
- `blackout`, `block_udp`, `mtu`: क्रेन-व्यत्यय, फक्त UDP-अडथळा, पाथ MTU ब्लॅकहोल.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel सक्रिय क्यू व्यवस्थापन.
- `tcp_rto`: विश्वासार्ह TCP वाहकामध्ये पॅकेट-हानीनंतर पुनर्प्रेषण-प्रतीक्षा.

`SimLinkStat` प्रत्येक दिशेतील पाठवणी/प्राप्ती बाइट्स/पॅकेट्स, तसेच यादृच्छिक, क्यू, टोकन-बकेट, NAT, MTU, CoDel, ब्लॅकहोल यांसारख्या पॅकेट-हानी-कारणे, ECN मार्क व TCP पुनर्प्रेषण-गणना एकत्रित करते.

### `SimNat`

`SimNat` हा `NatType` नुसार मार्गदर्शित वास्तविक अवस्थित गेटवे आहे: कोनिकल NAT साठी एंडपॉइंट-स्वतंत्र मॅपिंग राखतो, सममिती NAT साठी डेस्टिनेशन टपलनुसार पोर्ट वाटतो, व अनुक्रमे एंडपॉइंट-स्वतंत्र, पत्ता-संबंधित, पोर्ट-संबंधित इनबाउंड फिल्टरिंग अमलबार करते. `with_port_range` ने मॅपिंग पोर्ट-स्पेस संकुचित किंवा विस्तारित करून कठोर सममिती स्थिती निर्माण करता येते.

### सेशन्स चालवणे

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: सेशन्स-जोडीची पाठवणी-प्राप्ती व टायमर पुढे ने.
- `drive_flow_li(world, flow_li, step)`: अनेक `SimFlow` जोड्या एकाच बॉटलनेक नोडवर एकत्र पुढे ने.
- `run_pair(world, future_a, future_b, max_sim_dur)`: आभासी वेळेत दोन future एकत्र पोल करतो; पंचिंग सारख्या अॅसिंक्रोनस प्रक्रियांसाठी उपयुक्त.

### पंचिंग व रिले

`world.host(node_id)` `SimPunchHost` परत करते, जो `mpath_punch::PunchHost` अमलबार करून वास्तविक पंचिंग धोरणे सिम्युलेटेड नोडवर चालवू देतो. `SimControlPair::new(world, ep_a, ep_b, one_way)` प्रसार-विलंब असलेली नियंत्रण-चॅनेल जोडी तयार करते, `ControlChannel` व `PunchSignal` दोन्ही अमलबार करते.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` कोणत्याही क्रेनवर 4 बाइट `ChannelData` हेडर जोडून चॅनेलनुसार रिले ट्रॅफिक मल्टिप्लेक्स करते; `RelayQueue::push_drop_oldest` व `PushOutcome` मर्यादित क्यू व ड्रॉप धोरण देतात, `ChannelDataHdr` हेडर-एन्कोडिंग-डिकोडिंग जबाबदार.

### पॅकेट-कॅप्चर व ट्रेस

`PcapWriter` libpcap स्वरूपात लिहू शकते, Wireshark ने तपासण्यास सोयीस्कर; `SimPacketTrace` पाठवलेल्या प्रत्येक पाकिटाचा नोड, पॅकेट-प्रकार, क्रमांक व लांबी नोंदवते, ओव्हरहेड व FEC प्रमाणाची गणना करण्यासाठी.

### संबंधित crate

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：चाचणीसाठीचे I/O-हीन सत्र।
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：लिंक व बफरची अमूर्तीकरणे।
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT प्रकारांची व्याख्या।
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：अनुकारित होस्टवर हलमपंचिंग धोरण चालवणे।
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：त्याच सत्राची वास्तविक रनटाइमवर अंमलबजावणी।
