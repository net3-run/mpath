# बहु-पथ विश्वसनीय ट्रांसमिशन प्रोटोकॉल

`MpSession` एक I/O-रहित बहु-पथ विश्वसनीय ट्रांसमिशन स्टेट मशीन है: कॉलर प्राप्त डेटाग्राम और `Instant` फीड करता है, तथा प्रतीक्षित डेटाग्राम निकालता है। हांडशेक, प्रत्येक पथ का स्वतंत्र पैकेट-नंबर स्पेस, पथ-अतः चयनात्मक रि-ट्रांसमिशन, स्ट्रीम शेड्यूलिंग और कंगेशन कंट्रोल — ये सभी स्टेट मशीन के भीतर पूर्ण होते हैं।

एक ही सेशन में प्रत्येक स्ट्रीम के लिए `Control` / `Highspeed` / `Smooth` ट्रांसमिशन चैनल चुना जा सकता है; प्रत्येक पथ हाई-स्पीड और स्मूद दोनों कंगेशन-कंट्रोल चैनल बनाए रखता है; पथ जोड़े, रिटायर, ऑन-प्लेस टेकओवर और रीबाउंड किए जा सकते हैं, जो मल्टी-नेटवर्क-कार्ड, रॉमिंग और फेलओवर के लिए उपयोगी हैं।

कोर किसी भी असिंक रनटाइम पर निर्भर नहीं करता। वायर फॉरमेट [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) का पुनर्नियोजन करता है, कंगेशन एल्गोरिदम [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) का; असिंक ड्राइव के लिए [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) और [hio](https://atomgit.com/net3/hio) देखें।

## प्रदर्शन

${ ./bench/overview.md }

## उपयोग और इंटरफेस

```rust
//! मेमोरी लूपबैक क्यूप पर दो रनटाइम-रहित `MpSession` पीयर स्थापित करके डेटा आदान-प्रदान का प्रदर्शन।

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // इस चक्र के प्रतीक्षित डेटाग्राम निकालें, पैकेट-दर-पैकेट पीयर को सौंपें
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

  // सर्वर पक्ष स्थानीय पोर्ट पूर्व-नियुक्त करता है, क्लाइंट पक्ष सक्रिय रूप से सर्वर पथ जोड़ता है
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // हांडशेक चलाते रहें जब तक दोनों Active अवस्था में न आ जाएं
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // हाई-स्पीड ऑर्डरड स्ट्रीम खोलें, लिखें और समाप्त करें
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // पीयर के रीकॉम्पोज़िशन को ड्राइव करें, पूर्ण चंक निकालें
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

`new(role, cfg, local_port_li, now)` से सेशन बनता है; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` से कनेक्शन स्थिति देखी जा सकती है।

डेटा इनपुट `on_datagram(path_id, &[u8], now)` और ज़ीरो-कॉपी `on_datagram_bytes(path_id, Bytes, now)` हैं; लौटे मान में खपत हुए बाइट की संख्या होती है। डेटा आउटपुट `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` है, या `TxSink` का `poll_transmit_into` इस्तेमाल करके कॉलर के बफर पूल में इन-प्लेस लिखा जा सकता है। `next_timer(now)` अगला ड्राइव-योग्य क्षण लौटाता है।

स्ट्रीम इंटरफेस: `open_stream(class, ordered)` से स्ट्रीम बनती है, `queue_send` / `queue_send_or_return` से लिखें, `finish_stream` से ट्रांसमिशन समाप्त करें, `poll_chunk` से `Chunk { stream, data, fin }` निकालें, और `set_stream_class` से सक्रिय स्ट्रीम का चैनल ऑन-प्लेस बदलें।

सेशन-स्तरीय अविश्वसनीय डेटाग्राम `max_datagram_payload`, `queue_datagram` और `poll_datagram` द्वारा संभाले जाते हैं।

### पथ प्रबंधन

`add_path` / `add_path_with_caps` / `add_path_with_meta` से पथ जोड़ा जाता है और पथ क्रमांक लौटाया जाता है। `add_path_with_meta` एड्रेस फ़ैमिली के आधार पर प्रारंभिक MTU और प्रोबिंग सीमा चुनता है: IPv4 1340 बाइट से शुरू, सीमा 1472; IPv6 1200 बाइट से शुरू, सीमा 1452; जायंट-फ्रेम हिंट 8972 तक जा सकती है। `MAY_FRAGMENT` के साथ ऊपर की ओर प्रोबिंग छोड़ दी जाती है; फ्रैगमेंटेशन-रहित सपोर्ट में `on_path_emsgsize` से शून्य RTT में ऊपरी सीमा संकुचित होती है, फिर प्लेटफ़ॉर्म-विशिष्ट और अर्ली-स्टॉप स्टेप-साइज के अनुसार ऊपर की ओर प्रोब की जाती है। छोटे पैकेट सामान्य होते रहें लेकिन बड़े पैकेट लगातार खो जाएं तो ब्लैकहोल का निर्णय किया जाता है; 1200 पर वापस गिराकर 3, 8, 15, 30 सेकंड बैकऑफ़ के साथ पुनः प्रोब किया जाता है।

- `add_path_at` से नए लिंक द्वारा रिटायर्ड स्लॉट का ऑन-प्लेस टेकओवर होता है, लाइन पैकेट-नंबर स्थिति बनाई रहती है।
- `retire_path` / `retire_stale_path` से निर्दिष्ट या लंबे समय तक अनुत्तरित पथ रिटायर किए जाते हैं; `free_path_slot_cnt` से उपलब्ध रिकवरबल स्लॉट देखे जा सकते हैं।
- `rebind_path` से एड्रेस बदलने के बाद पीयर रीबाउंड होता है; `find_rebind_path` से रीबाउंड-योग्य पथ खोजा जाता है।
- `on_path_lost` से पथ-हानि का चिह्न लगता है; `drain_path` इन-फ्लाइट पैकेट खाली करके पथ बंद करता है।
- `register_peer_addr` / `is_known_peer` से स्वीकार्य पीयर एड्रेस बनाए रखे जाते हैं; `observed_addr` / `announce_observed_addr` से NAT-अवलोकित एड्रेस संभाले जाते हैं।

### स्ट्रीम, कंगेशन और डेटाग्राम

`StreamClass` में `Control` (सिग्नलिंग और डिरेक्टरी), `Highspeed` (फोरग्राउंड बल्क) और `Smooth` (बैकग्राउंड और लो-लेटेंसी) शामिल हैं; शेड्यूलिंग क्रम `Control > Highspeed > Smooth` है, `Smooth` में स्टारवेशन रोकने हेतु न्यूनतम रिजर्व होता है। `set_congestion_mode(mode, now)` से सभी गैर-विश्वसनीय पथों पर `mpath-cc` मोड बदला जाता है।

`PathState` के मान `Probe`, `Active`, `Standby`, `Draining`, `Closed` हैं; `is_live` से यह देखा जा सकता है कि ट्रैफिक संभालना जारी है या नहीं। `CloseReason` में सामान्य बंद, टाइमआउट, बुज़ी, प्रोटोकॉल त्रुटि, रिजेक्ट, वर्जन मेल-न-खोजना और सेशन मेल-न-खोजना आदि शामिल हैं।

### अवलोकन

`stats()` से `SessionStats` लौटता है, जिसमें स्थिति, सेशन क्रमांक, पथ संख्या, सक्रिय पथ संख्या, विंडो और इन-फ्लाइट बाइट, डिलीवरी रेट और पेसिंग रेट, न्यूनतम `srtt`, अधिकतम क्यू-लेटेंसी, सबसे खराब पैकेट-लॉस रेट, रि-ट्रांसमिट पैकेट संख्या, रीसीव बफर और ट्रांसमिट क्यूप शामिल हैं।

`path_stat_into(&mut Vec<PathStat>)` से पथ-वार स्नैपशॉट भरा जाता है; फ़ील्ड में `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu` शामिल हैं। `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` से एकल-आइटम क्वेरी मिलती हैं।

### वायर फॉरमेट और FEC

`wire` मॉड्यूल 11-बाइट पैकेट हेडर, कंपोजेबल फ्रेम, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` और `PacketKind` जैसे टाइप एक्सपोर्ट करता है; सेशन के बाहर पैकेट बना या जांचा जा सकता है।

`fec` मॉड्यूल `FecEncoder`, `FecDecoder` और `FecParityFrame` एक्सपोर्ट करता है; सेशन के बाहर ग्रुप्ड फॉरवर्ड एरर-कॉर्रेक्शन प्रदान करता है। `MpConfig` का `fec_group_len` और `fec_parity_cnt` सेशन के भीतर डिफ़ॉल्ट अनुपात नियंत्रित करते हैं।

### कॉन्फ़िगरेशन

| फ़ील्ड                             | डिफ़ॉल्ट मान   | अर्थ                                    |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | प्रारंभिक और अधिकतम MTU                 |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | सेशन विंडो                              |
| `path_max`                         | 32             | पथ सीमा                                 |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | डिलेड और फ़्रीक्वेंसी-रिड्यूस्ड एकरॉजिट |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | कीपैलिव और आइडल टाइमआउट                 |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC ग्रुप और पैरिटी पैकेट संख्या        |
| `cc`                               | डिफ़ॉल्ट       | पथ कंगेशन-कंट्रोल कॉन्फ़िगरेशन          |

## प्रदर्शन मूल्यांकन विवरण

${ ./bench/detail.md }
