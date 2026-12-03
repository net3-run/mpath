# बहुमार्गी विश्वसनीय प्रसारण प्रोटोकॉल

`MpSession` ही I/O-मुक्त बहुमार्गी विश्वसनीय प्रसारण स्टेट मशीन आहे: कॉलरने प्राप्त डेटाग्राम आणि `Instant` दिल्यास, पाठवायचे डेटाग्राम मिळतात. हँडशेक, प्रत्येक मार्गाचा स्वतंत्र पाकिट क्रमांक स्पेस, क्रॉस-मार्ग सिलेक्टिव्ह रिट्रान्समिशन, स्ट्रीम शेड्यूलिंग आणि कॉन्जेस्शन कंट्रोल हे सर्व स्टेट मशीनमध्ये पूर्ण होतात.

एकाच सेशन्मध्ये स्ट्रीमनुसार `Control` / `Highspeed` / `Smooth` ट्रांसमिशन चॅनेल निवडता येते; प्रत्येक मार्गामध्ये हाय-स्पीड आणि स्मूथ अशी दोन कॉन्जेस्शन कंट्रोल चॅनेल ठेवली जातात; मार्ग जोडता, रिअायर करता, इन-प्लेस टेकओवर आणि रिबाइंड करता येतात — हे बहु नेटवर्क इंटरफेस, रोव्हिंग आणि फॉल्ट-ओवरसाठी वापरतात.

कोअर असिंक्रोनस रनटाइमवर अवलंबून नाही. वायर फॉर्मॅट [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) पासून पुनर्वापरले जातात, कॉन्जेस्शन अल्गोरिदम [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) पासून पुनर्वापरले जातात; असिंक्रोनस ड्रायव्हरसाठी [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) आणि [hio](https://atomgit.com/net3/hio) पहा.

## प्रदर्शन

${ ./bench/overview.md }

## वापर आणि इंटरफेस

```rust
//! मेमरी लूपबॅक क्युवर दोन रनटाइम-मुक्त `MpSession` पीअर तयार करून डेटा एक्सचेंज करून दाखवणे.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // या राउंडमधील पाठवायचे डेटाग्राम काढून, प्रत्येक पाकिट पीअरकडे द्या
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

  // सर्व्हरने लोकल पोर्ट प्रीसेट करावा; क्लायंटने सक्रियपणे सर्व्हर मार्ग जोडावा
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // राउंड-ट्रिप हँडशेक, दोन्ही Active होईल यापर्यंत
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // हाय-स्पीड ऑर्डर्ड स्ट्रीम उघडा, लिहा आणि समाप्त करा
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // पीअरची रिकम्पोझिशन ड्राइव्ह करून, पूर्ण चंक्ड काढा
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

`new(role, cfg, local_port_li, now)` ने सेशन् तयार करते; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` ने कनेक्शन स्थिती चौकशी करतात.

डेटा इनपुट म्हणजे `on_datagram(path_id, &[u8], now)` आणि झीरो-कॉपी `on_datagram_bytes(path_id, Bytes, now)`; रिटर्न व्हॅल्यू म्हणजे खर्च झालेल्या बाइट्सची संख्या. डेटा आउटपुट म्हणजे `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, किंवा `TxSink` चे `poll_transmit_into` वापरून कॉलरच्या बफर पूलमध्ये इन-प्लेस लिहिणे. `next_timer(now)` येत्या ड्राइव्ह करायच्या टाइमला रिटर्न करते.

स्ट्रीम इंटरफेस: `open_stream(class, ordered)` ने स्ट्रीम तयार करते, `queue_send` / `queue_send_or_return` ने लिहिते, `finish_stream` ने ट्रांसमिशन समाप्त करते, `poll_chunk` ने `Chunk { stream, data, fin }` काढते, `set_stream_class` ने सक्रिय स्ट्रीमवर इन-प्लेस चॅनेल बदलता येते.

सेशन्-लेव्हल अ-विश्वसनीय डेटाग्राम `max_datagram_payload`, `queue_datagram` आणि `poll_datagram` द्वारे हाताळले जातात.

### मार्ग व्यवस्थापन

`add_path` / `add_path_with_caps` / `add_path_with_meta` ने मार्ग जोडले जाऊन मार्ग क्रमांक परत येतो. `add_path_with_meta` ने अ‍ॅड्रेस फॅमिलीनुसार इनिशियल MTU आणि प्रोबिंग मर्यादा निवडतात: IPv4 साठी 1340 बाइट्सपासून, मर्यादा 1472; IPv6 साठी 1200 बाइट्सपासून, मर्यादा 1452; जायंट फ्रेम सूचनेसाठी 8972 पर्यंत. `MAY_FRAGMENT` असल्यास अप-प्रोबिंग वगळतात; फ्रगमेंटेशन-मुक्त सपोर्ट असल्यास `on_path_emsgsize` द्वारे झीरो RTT मध्ये अपर मर्यादा लहान करतात, मग टेरिटरी आणि इअर्ली-स्टॉप स्टेपनुसार वरून प्रोब करतात. लहान पाकिट्स नॉर्मल असून मोठे पाकिट्स सलग लॉस्ट असल्यास ब्लॅकहॉल समजून, 1200 पर्यंत घटवून 3, 8, 15, 30 सेकंदांच्या बॅकऑफ्हनुसार पुन्हा प्रोब करतात.

- `add_path_at` ने नव्या लिंकद्वारे रिअायर्ड स्लॉट इन-प्लेस टेकओवर करते, लाइन पाकिट क्रमांक स्थिती जपावून.
- `retire_path` / `retire_stale_path` ने तपशीलवार किंवा दीर्घकाळ रिस्पॉन्स नसलेले मार्ग रिअायर करतात; `free_path_slot_cnt` ने रिक्लेम्बल स्लॉट्सची चौकशी करतो.
- `rebind_path` ने पत्ता बदलल्यानंतर पीअर पुन्हा बाइंड करते; `find_rebind_path` ने रिबाइंड करता येणाऱ्या मार्गाची शोधन करते.
- `on_path_lost` ने मार्ग लॉस्ट झाल्याचे निषेध करते; `drain_path` ने इन-ट्रान्झिट पाकिट्स ड्रेन करून बंद करते.
- `register_peer_addr` / `is_known_peer` ने स्वीकार्य पीअर पत्ते ठेवतात; `observed_addr` / `announce_observed_addr` ने NAT ऑब्झर्व्ड पत्ते हाताळतात.

### स्ट्रीम, कॉन्जेस्शन आणि डेटाग्राम

`StreamClass` मध्ये `Control` (सिग्नलिंग आणि डिरेक्टरी), `Highspeed` (फॉरग्राउंड बँच) आणि `Smooth` (बॅकग्राउंड आणि लो-लेटन्सी) विभागलेले आहेत; शेड्यूलिंग क्रम `Control > Highspeed > Smooth` आहे, `Smooth` ला स्टारव्हेशन रोखण्यासाठी किमान लिव्हल ठेवले आहे. `set_congestion_mode(mode, now)` ने सर्व नॉन-रीलिएबल मार्गांवर `mpath-cc` मोड बदलतो.

`PathState` हे `Probe`, `Active`, `Standby`, `Draining`, `Closed` असू शकते; `is_live` ने ट्रॅफिक बेअर करता येईपर्यंत तपासतो. `CloseReason` ने नॉर्मल क्लोज, टाइमआउट, बसी, प्रोटोकॉल एरर, रिजेक्शन, वर्जन मismatch आणि सेशन् mismatch यांचे भेद करते.

### निरीक्षण

`stats()` ने `SessionStats` परत करते, ज्यामध्ये स्थिती, सेशन् क्रमांक, मार्ग संख्या, सक्रिय मार्ग संख्या, विंडो आणि इन-ट्रान्झिट बाइट्स, डिलिव्हरी रेट आणि पेसिंग रेट, किमान `srtt`, कमाल क्यु इंट्रोझन, सर्वात वाईट पाकिट लॉस रेट, रिट्रान्समिटेड पाकिट संख्या, रिसिव्ह बफर आणि ट्रांसमिट क्यु समाविष्ट आहेत.

`path_stat_into(&mut Vec<PathStat>)` ने मार्ग-वार स्नॅपशॉट भरतो; फील्ड्समध्ये `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu` आहेत. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` ने सिंगल-आयटम क्वेरी देतात.

### वायर फॉर्मॅट आणि FEC

`wire` मॉड्यूलने 11-बाइट हेडर, कंपोजेबल फ्रेम्स, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` आणि `PacketKind` यांसारखे टाइप्स एक्सपोर्ट करते; सेशन्शिवाय पाकिट्स तयार किंवा तपासता येतात.

`fec` मॉड्यूलने `FecEncoder`, `FecDecoder` आणि `FecParityFrame` एक्सपोर्ट करते; सेशन् व्यतिरिक्त ग्रुप्ड फॉरवर्ड इरर कॉरेक्शन देते. `MpConfig` मधील `fec_group_len` आणि `fec_parity_cnt` ने सेशन्मधील डिफॉल्ट प्रमाण नियंत्रित करतात.

### कॉन्फिगरेशन

| फील्ड                              | डिफॉल्ट व्हॅल्यू | अर्थ                              |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472      | इनिशियल आणि मॅक्स MTU             |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB   | सेशन् विंडो                       |
| `path_max`                         | 32               | मार्ग मर्यादा                     |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16        | डिले आणि ACK दर कमी करणे          |
| `keepalive` / `idle_timeout`       | 15 s / 60 s      | कीपअलाइव्ह आणि आइडल टाइमआउट       |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0            | FEC ग्रुप आणि पॅरिटी पाकिट संख्या |
| `cc`                               | डिफॉल्ट          | मार्ग कॉन्जेस्शन कंट्रोल कॉन्फिग  |

## प्रदर्शन मूल्यांकन तपशील

${ ./bench/detail.md }
