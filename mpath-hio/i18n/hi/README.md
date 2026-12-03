# hio पर आधारित मल्टी-पैथ ट्रांसफ़र एडैप्टेशन लेयर

`mpath-hio` sans-I/O के [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) सत्र को [hio](https://atomgit.com/net3/hio) रनटाइम से जोड़ता है।

एक रिैक्टॉर टास्क सत्र अवस्था धारण करता है, कुछ प्रेषण-प्राप्ति टास्क निचले स्तर के लिंक संचालित करते हैं, और क्रॉस-थ्रेड कॉलर बाउंडेड शार्ड हैंडल के माध्यम से रिैक्टॉर से संचार करते हैं। यह क्रेस्ट केवल एडैप्टेशन करता है: ज़ीरो-कॉपी पेज पूल, UDP/TCP किराएदार, साझा पोर्ट मल्टीप्लेक्सिंग और पिंच-हॉस्ट, hio के रनटाइम और शेड्यूलिंग की पुनर्निर्माण नहीं करता।

## प्रदर्शन तुलना

${ ./bench/overview.md }

## उपयोग और इंटरफ़ेस

```rust
//! hio रनटाइम पर डुअल-लिंक UDP मल्टी-पैथ सत्र स्थापित करने और एक स्ट्रीम संवहन करने का प्रदर्शन।

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // सर्वर पोर्ट 0 पर दो UDP लिंक बाइंड करता है, accept होने के बाद ही वास्तव में पोर्ट संभालता है
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // क्लाइंट समान पते पर दो लिंक बाइंड करता है, और सर्वर के वास्तविक पते से सममित दो पथ स्थापित करता है
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // एक क्रमबद्ध उच्च-गति स्ट्रीम खोलता है, भेजते ही FIN के साथ लेखन दिशा बंद करता है
    let stream = client
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;
    client
      .handle()
      .send(stream, Bytes::from_static(b"hello mpath-hio"), true)
      .await?;

    let chunk = server
      .handle()
      .recv()
      .await
      .ok_or_else(|| io::Error::other("no chunk"))?;
    println!("{} बाइट प्राप्त हुए", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

पूरा कोड [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs) देखें।

### `SlabPage` और `LocalSlabPool`

`SlabPage` थ्रेड-लोकल आरना से प्राप्त पुनर्योग्य पेज है, `SLAB_CAP` 2 KiB है। यह `mpath_link::OwnedBuf` कार्यान्वित करता है, और हेड कर्सर से आरक्षित स्थान दर्ज करता है:

- `clear` / `copy_from` / `try_copy_from`：समान मेमॉरी ब्लॉक का पुनर्नियोजन कर सामग्री पुनर्लेखन।
- `reserve_head` / `advance` / `unadvance`：लिंक पर इन-प्लेस हेड जोड़ना/हटाना, पेयलोड का स्थानांतरण नहीं।
- `prepare_for_rx` / `prepare_len`：प्राप्ति से पहले लंबाई और लेखन-योग्य इंटरवल का संचालन।

`LocalSlabPool::new(prealloc)` एरिना पूर्व-आवंटित करता है, `take` डिफ़ॉल्ट पेज लेता है, `take_for(cap)` वह न्यूनतम पेज लेता है जो `cap` को समा सके, `SlabPage` `Drop` के साथ तुरंत पूल में वापस लौट जाता है, `trim_idle_rss` निष्क्रिय समय में भौतिक पेजों को सिस्टम को वापस देता है।

### UDP और TCP किराएदार

`HioUdpLink` एक संचायित UDP सॉकेट को एन्वेलप्स करता है, `AsyncLink<SlabPage>` कार्यान्वित करता है:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`：एकल सॉकेट या क्रमिक पोर्ट पूल।
- `bind_reuse_port`：मल्टी-कोर वर्कर को समान पोर्ट साझा करता है, कर्नल को स्ट्रीम के अनुसार वितरण का कार्य सौंपता है।
- निर्माण पर GSO और Linux `UDP_GRO` का अन्वेषण; `with_mtu` संकेतित पैथ MTU को ओवरराइट करता है।
- `set_ttl` IPv4 TTL या IPv6 होप काउंट सेट करता है, `set_ecn` आउटबाउंड ECN मार्किंग टॉगल करता है।

`TcpLink` `[u16_be लंबाई | पेलोड]` फ़्रेमिंग वाली विश्वसनीय स्ट्रीम प्रदान करता है, `LinkCaps::RELIABLE_STREAM` घोषित करता है और 2-बाइट आरक्षित हेडर तथा `hio::buf::ByteBufMut` के माध्यम से शून्य-कॉपी फ़्रेमिंग भेजना/प्राप्त करना समर्थित करता है (इसके अतिरिक्त `recv_frame_bytes_mut` प्रदान करता है जो सीधे नियंत्रणीय `BytesMut` फ़्रेम काटता है)। `connect` लिंक स्थापित करता है, `connect_reuse` और `sim_open_reuse` TCP साथ-साथ खोलने (simultaneous open) का समर्थन करते हैं, `TcpListener::bind` और `accept` कनेक्शन स्वीकार करते हैं। `TcpError` और `TcpResult` त्रुटियों को एकत्रित करते हैं।

### `HioMpConn` और `HioMpListener`

`HioMpConn` एकल सत्र कनेक्शन हैंडल है, निचले स्तर का रिैक्टॉर बंद होने तक चलता रहता है:

- `connect(link_li, peer_addr_li, cfg)`：क्लाइंट डायलिंग, पैथ `(link, peer_addr)` के जोड़ों में स्थापित होती हैं।
- `listen(link_li, cfg)`：सर्वर बाइंड किए लिंक पर सत्र बनाता है।
- `from_punched(role, path_li, cfg)`：पिंच-होलिंग से प्राप्त `PunchedPath` का प्रत्यक्ष उपयोग, स्थानीय और दूरस्थ को एक-एक करके संगत रखता है।
- `handle()`：क्रॉस-कोर वर्कर का `&MpShardHandle` प्राप्त करता है।
- `local_addr_li()`：निचले स्तर लिंक का बाइंड पता।
- `path_adder()` / `add_punched_path` / `add_punched_path_li`：चालू सत्र में पैथ का हॉट-ऐड।
- `path_delivered_li()` / `path_rx_byte_li()`：पैथ-वार acked / RX बाइट का संचयी योग।
- `telemetry()`：नॉन-ओवनिंग टेलीमेट्री रीड हैंडल।
- `into_handle()`：हैंडल का उपभोग, `MpShardHandle` को क्रॉस-थ्रेड स्थानांतरण हेतु ले लेता है।

`HioMpListener::plan(addr, port_cnt, cfg)` केवल बाइंडिंग योजना दर्ज करता है, `accept` पर hio रनटाइम में पोर्ट बाइंड कर सर्वर `HioMpConn<HioUdpLink>` लौटाता है; `plan_addr_li` निर्दिष्ट पते का पुनर्नियोजन कर सकता है।

### साझा सत्र हैंडल `MpSessionHandle`

`HioMpConn` और `MuxSessionHandle` दोनों `Deref` के माध्यम से `MpSessionHandle` का पुनर्नियोजन करते हैं, स्ट्रीम, डेटाग्राम, हैंडशेक और इकाई विधाएँ केवल एक बार कार्यान्वित होती हैं:

- `open_stream` / `send` / `recv`：विश्वसनीय स्ट्रीम।
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`：अविश्वसनीय डेटाग्राम।
- `close`：संयुक्त बंद करना।
- `wait_established` / `is_established`：हैंडशेक पूर्णता का प्रतीक्षा या परीक्षण।
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`：इकाई और पैथ स्नैपशॉट।
- `handle()`：`MpShardHandle` प्राप्त करता है।

### `MpShardHandle`

क्रॉस-कोर कोरूटिन और रिैक्टॉर के बीच बाउंडेड हैंडल, `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, डेटाग्राम भेजने-प्राप्त करने और `close` का समर्थन करता है। यह `Rc<RefCell<_>>` सत्र अवस्था को रिैक्टॉर थ्रेड से बाहर ले जाने से रोकता है।

### `HioMpMux` और `MuxSessionHandle`

`HioMpMux` ऑबफ्यूकेटेड सत्र ID के अनुसार साझा UDP पोर्ट और एक TCP लीस्टनिंग पोर्ट का पुनर्नियोजन करता है:

- `new(udp_li, tcp_listener_li)`：सिंगल-थ्रेड मल्टीप्लेक्सर प्रारंभ करता है।
- `register(key, cfg)`：`ObfsKey` से सत्र पंजीकरण, `MuxSessionHandle` लौटाता है।
- `attach_udp_link` / `attach_tcp_link`：रोमिंग या फॉलबैक किराएदार को मौजूदा सत्र से जोड़ता है।
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`：प्रबंधन-तल पूछताछ।
- `send_punch`：साझा UDP सॉकेट से ऑबफ्यूकेटेड पिंच-होलिंग प्रोब पैकेट प्रसारित करता है।
- `dial_mux_tcp`：विरुद्धवर्ती साझा TCP लीस्टनिंग पोर्ट पर डायल करता है और प्रमाणीकरण पूर्ण करता है।

`MuxSessionHandle` `HioMpMux` के भीतर पंजीकृत एकल सत्र हैंडल है:

- `session_id()`：पंजीकृत सत्र संख्या।
- `path_cnt()`：मल्टीप्लेक्सर के माध्यम से पंजीकृत वर्तमान पैथ की संख्या।
- बाक़ी स्ट्रीम, डेटाग्राम, हैंडशेक और इकाई विधाएँ `Deref` के माध्यम से `MpSessionHandle` का पुनर्नियोजन करती हैं।

`mux_driver_cfg`, `mux_runtime_builder` और `tcp_rx_cap` सर्वर अनुशंसित कॉन्फ़िगरेशन प्रदान करते हैं।

### पिंच-हॉस्ट

`HioPunchHost` [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) का `PunchHost` कार्यान्वित करता है, UDP बाइंडिंग, पोर्ट पूल, TCP सिमल्टेनियस ऑपन, स्लीप और घड़ी प्रदान करता है, जिससे पिंच-होलिंग रणनीतियाँ वास्तविक सॉकेट पर प्रत्यक्ष रूप से चल सकती हैं।

`ObfsPunchHost::new(key, dir_client)` इस पर एक अतिरिक्त [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) स्तर जोड़ता है, ताकि सभी पिंच-होलिंग रणनीतियाँ ऑबफ्यूकेटेड लिंक पर पारदर्शी रूप से कार्य करें; `new_aead256` दिशात्मक AES-256-GCM कुंजी का उपयोग करता है।

### संबंधित क्रेस्ट

- [hio](https://atomgit.com/net3/hio)：निचले स्तर पूरा-होने-आधारित असिंक रनटाइम और सॉकेट।
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：मल्टी-पैथ प्रोटोकॉल स्टेट मशीन।
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：लिंक अमूर्ता और बफ़र ट्रेट।
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)：ऑबफ्यूकेशन और AEAD एन्वैलपिंग।
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：पिंच-होलिंग रणनीति और समन्वय।

## प्रदर्शन मूल्यांकन विवरण

${ ./bench/detail.md }
