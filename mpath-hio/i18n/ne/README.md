# hio मा आधारित मल्टिपाथ ट्रान्समिसन एडाप्टेसन लेयर

`mpath-hio` ले sans-I/O को [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) सेसनलाई [hio](https://atomgit.com/net3/hio) रनटाइमसँग जोड्छ।

एउटा reactor टास्कले सेसन अवस्था सम्हाल्छ, केही पठन–प्राप्ति टास्कले तल्लो तहका लिङ्क चलाउँछन्, र थ्रेडहरू पार गरी कल गर्ने पक्षले सीमित फ्र्यागमेन्ट ह्यान्डलमार्फत reactor सँग सञ्चार गर्छ। यो crate ले केवल एडाप्टेसन गर्छ: जीरो-कपी पेज पुल, UDP/TCP भेक्टर, साझा पोर्ट मल्टिप्लेक्सिङ र पोर्ट-होलिङ होस्ट; यसले hio को रनटाइम र स्किड्युलरलाई दोहोर्‍याएर कार्यान्वयन गर्दैन।

## प्रदर्शन तुलना

${ ./bench/overview.md }

## प्रयोग र इन्टरफेस

```rust
//! hio रनटाइममा दुई-लिङ्क UDP मल्टिपाथ सेसन स्थापना गरी एउटा स्ट्रिम पठाउने प्रदर्शन।

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // सर्भरले पोर्ट 0 मा दुईवटा UDP लिङ्क बाइन्ड गर्छ; accept भएपछि मात्र वास्तविक पोर्ट ओगटिन्छ।
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // क्लाइन्टले एउटै ठेगानामा दुईवटा लिङ्क बाइन्ड गर्छ र सर्भरको वास्तविक ठेगाना प्रयोग गरी सममित दुईवटा पाथ स्थापना गर्छ।
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // क्रमबद्ध उच्चगतिको स्ट्रिम खोलेर पठाएपछि तुरुन्तै FIN सहित लेखन दिशा बन्द गरिन्छ।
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
    println!("{} बाइट प्राप्त भयो", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

पूर्ण कोड [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs) मा हेर्नुहोस्।

### `SlabPage` र `LocalSlabPool`

`SlabPage` थ्रेड-स्थानीय arena बाट पुनःप्रयोग गर्न सकिने पेज हो, र `SLAB_CAP` 2 KiB हो। यसले `mpath_link::OwnedBuf` कार्यान्वयन गर्छ र हेडर कर्सर प्रयोग गरी आरक्षित स्थान दर्ज गर्छ:

- `clear` / `copy_from` / `try_copy_from`: एउटै मेमोरी पुनःप्रयोग गरी सामग्री पुनःलेखन गर्छ।
- `reserve_head` / `advance` / `unadvance`: लिङ्कमै हेड थप्ने, हटाउने र पछिल्लो अवस्थामा फर्काउने; लोड स्थानान्तरण गर्दैन।
- `prepare_for_rx` / `prepare_len`: प्राप्तिअघि लम्बाइ र लेखनयोग्य अन्तराल तयार पार्छ।

`LocalSlabPool::new(prealloc)` ले arena पूर्व-आवंटन गर्छ, `take` ले डिफल्ट पेज लिन्छ, `take_for(cap)` ले `cap` समावेश गर्न सक्ने न्यूनतम पेज लिन्छ, `SlabPage` लाई `Drop` हुनासाथ पुलमा तुरुन्तै फिर्ता गरिन्छ, र `trim_idle_rss` ले निष्क्रिय अवस्थामा भौतिक पेजहरू सिस्टमलाई फिर्ता गर्छ।

### UDP र TCP भेक्टर

`HioUdpLink` ले ट्युन गरिएको UDP socket लाई प्याकेज गरी `AsyncLink<SlabPage>` कार्यान्वयन गर्छ:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: एकल socket वा क्रमिक पोर्ट पुल।
- `bind_reuse_port`: धेरै-कोर worker लाई एउटै पोर्ट साझा गर्न दिन्छ; केर्नेलले स्ट्रिमअनुसार वितरण गर्छ।
- निर्माणका बेला GSO र Linux को `UDP_GRO` पत्ता लगाउँछ; `with_mtu` ले सूचना दिइएको पाथ MTU ओभरराइट गर्छ।
- `set_ttl` ले IPv4 TTL वा IPv6 होप काउन्ट सेट गर्छ, र `set_ecn` ले आउटगोइङ ECN मार्किङ स्विच गर्छ।

`TcpLink` ले `[u16_be लम्बाइ | लोड]` फ्रेमिङमा विश्वसनीय स्ट्रिम उपलब्ध गराउँछ, `LinkCaps::RELIABLE_STREAM` घोषणा गर्छ, र 2-बाइट आरक्षित हेडर तथा जीरो-कपी `BytesMut` बफर समर्थनमार्फत फ्रेमिङ पठन–प्राप्ति गर्छ (थप रूपमा `recv_frame_bytes_mut` ले नियन्त्रित `BytesMut` फ्रेम सिधै काटेर निकाल्न दिन्छ)। `connect` ले लिङ्क स्थापना गर्छ, `connect_reuse` र `sim_open_reuse` ले TCP एकैसाथ खोल्न समर्थन गर्छन्, र `TcpListener::bind` तथा `accept` ले कनेक्सन स्वीकार गर्छन्। `TcpError` र `TcpResult` ले त्रुटिहरू सङ्कलन गर्छन्।

### `HioMpConn` र `HioMpListener`

`HioMpConn` एकल सेसन कनेक्सन ह्यान्डल हो; तल्लो तहको reactor बन्द नभएसम्म चलिरहन्छ:

- `connect(link_li, peer_addr_li, cfg)`: क्लाइन्टले डायल गर्छ; पाथहरू `(link, peer_addr)` का जोडीमा स्थापना हुन्छन्।
- `listen(link_li, cfg)`: सर्भरले पहिलेबाट बाइन्ड गरिएको लिङ्कमा सेसन स्थापना गर्छ।
- `from_punched(role, path_li, cfg)`: पोर्ट-होलिङबाट प्राप्त `PunchedPath` सिधै प्रयोग गर्छ, स्थानीय र दूरस्थ पक्षबीच एक-सँग-एक मिलान कायम राख्छ।
- `handle()`: क्रस-कोर worker का लागि `&MpShardHandle` प्राप्त गर्छ।
- `local_addr_li()`: तल्लो तहको लिङ्क बाइन्ड ठेगाना।
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: चलिरहेको सेसनमा पाथ हट-एड गर्छ।
- `path_delivered_li()` / `path_rx_byte_li()`: प्रत्येक पाथका लागि acked / RX बाइट सञ्चित गर्छ।
- `telemetry()`: telemetry नधारण गरी पढ्ने ह्यान्डल।
- `into_handle()`: ह्यान्डल उपभोग गरी `MpShardHandle` लिएर थ्रेडहरू पार गरी स्थानान्तरण गर्न सकिन्छ।

`HioMpListener::plan(addr, port_cnt, cfg)` ले केवल बाइन्डिङ योजना दर्ज गर्छ; `accept` गर्दा hio रनटाइमभित्र पोर्ट बाइन्ड गरी सर्भरको `HioMpConn<HioUdpLink>` फर्काउँछ; `plan_addr_li` ले निर्दिष्ट ठेगाना पुनःप्रयोग गर्न सक्छ।

### साझा सेसन ह्यान्डल `MpSessionHandle`

`HioMpConn` र `MuxSessionHandle` दुवैले `Deref` मार्फत `MpSessionHandle` पुनःप्रयोग गर्छन्; स्ट्रिम, डेटाग्राम, ह्यान्डसेक र सांख्यिकी सम्बन्धी विधिहरू एकपटक मात्र कार्यान्वयन गरिएका छन्:

- `open_stream` / `send` / `recv`: विश्वसनीय स्ट्रिम।
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: अविश्वसनीय डेटाग्राम।
- `close`: सुव्यवस्थित रूपमा बन्द गर्ने।
- `wait_established` / `is_established`：ह्यान्डसेक सम्पन्न हुने प्रतीक्षा गर्नु वा त्यसको अवस्था जाँच्नु।
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`：तथ्याङ्क तथा पाथ स्न्यापशट।
- `handle()`：`MpShardHandle` प्राप्त गर्नु।

### `MpShardHandle`

कोरहरूबीचका कोरुटिन र reactor बीचको सीमित ह्यान्डलले `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, डेटाग्राम पठाउने-लिने र `close` समर्थन गर्छ। यसले `Rc<RefCell<_>>` सेशन अवस्थालाई reactor थ्रेडबाहिर लैजानबाट रोक्छ।

### `HioMpMux` र `MuxSessionHandle`

`HioMpMux` ले मिस्रित सेशन ID का आधारमा साझा UDP पोर्ट र एउटा TCP लिसनिङ पोर्ट पुनःप्रयोग गर्छ:

- `new(udp_li, tcp_listener_li)`：एकल-थ्रेड मल्टिप्लेक्सर सुरु गर्नु।
- `register(key, cfg)`：`ObfsKey` मार्फत सेशन दर्ता गरी `MuxSessionHandle` फिर्ता गर्नु।
- `attach_udp_link` / `attach_tcp_link`：रोमिङ वा फेलब्याक क्यारियरलाई मौज्दात सेशनसँग जोड्नु।
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`：प्रबन्धन-स्तरीय जाँच।
- `send_punch`：साझा UDP socket बाट मिस्रित पन्चिङ प्रोब प्याकेट पठाउनु।
- `dial_mux_tcp`：विपरीत पक्षको साझा TCP लिसनिङ पोर्टमा डायल गरी प्रमाणीकरण सम्पन्न गर्नु।

`MuxSessionHandle` भनेको `HioMpMux` भित्र दर्ता गरिएको एकल सेशन ह्यान्डल हो:

- `session_id()`：दर्ता गरिएको सेशन नम्बर प्राप्त गर्नु।
- `path_cnt()`：मल्टिप्लेक्सरमार्फत दर्ता गरिएका वर्तमान पाथहरूको सङ्ख्या।
- बाँकी स्ट्रिम, डेटाग्राम, ह्यान्डसेक र तथ्याङ्क विधिहरूले `Deref` मार्फत `MpSessionHandle` पुनःप्रयोग गर्छन्।

`mux_driver_cfg`, `mux_runtime_builder` र `tcp_rx_cap` ले सर्भरतर्फका अनुशंसित कन्फिगरेसनहरू उपलब्ध गराउँछन्।

### पन्चिङ होस्ट

`HioPunchHost` ले [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) को `PunchHost` कार्यान्वयन गर्छ र UDP बाइन्डिङ, पोर्ट पुल, समानान्तर TCP खोल्ने क्षमता, निद्रा तथा क्लक उपलब्ध गराउँछ, जसले पन्चिङ रणनीतिलाई वास्तविक socket मा सिधै चलाउन सक्षम बनाउँछ।

`ObfsPunchHost::new(key, dir_client)` ले यसमाथि थप [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) को तह प्याक गर्छ, जसले सबै पन्चिङ रणनीतिलाई मिस्रित लिङ्कमा पारदर्शी रूपमा सञ्चालन गराउँछ; `new_aead256` ले दिशात्मक AES-256-GCM कुञ्जी प्रयोग गर्छ।

### सम्बन्धित crate

- [hio](https://atomgit.com/net3/hio)：तल्लो-स्तरीय कम्प्लिशन-आधारित एसिङ्क्रोनस रनटाइम र socket।
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：मल्टिपाथ प्रोटोकल स्टेट मेसिन।
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：लिङ्क एब्स्ट्र्याक्सन र बफरिङ trait।
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)：मिस्रण र AEAD प्याकेजिङ।
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：पन्चिङ रणनीति र समन्वय।

## कार्यसम्पादन मूल्याङ्कनको विस्तृत विवरण

${ ./bench/detail.md }
