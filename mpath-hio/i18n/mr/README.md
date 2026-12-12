# hio वर आधारित बहु-पथ ट्रान्सफर अ‍ॅड‍ॅप्टर लेयर

`mpath-hio` हे sans-I/O च्या [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) सेशन्स [hio](https://atomgit.com/net3/hio) runtime शी जोडते.

एक reactor कार्य सेशन्स स्थिती धारण करते; काही प्रेषण/स्वीकारणारी कार्य नीवळ लिंक्स चालवतात; आणि थ्रेड-पलीकडे कॉलर बाउंड सेगमेंटेड हँडलद्वारे reactor सह संवाद साधतात. हे crate फक्त adapt करते: zero-copy पेज पूल, UDP/TCP कॅरियर, शेअर्ड पोर्ट मल्टीप्लेक्सिंग आणि punch होस्ट; hio च्या runtime आणि scheduling पुन्हा implement करत नाही.

## प्रदर्शन तुलना

${ ./bench/overview.md }

## वापर आणि इंटरफेस

```rust
//! hio runtime वर दुहेरी लिंक UDP बहु-पथ सेशन्स तयार करणे व एक stream transmit करणे यांचे demonstration.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // सर्व्हर पोर्ट 0 वर दोन UDP लिंक्स bind करते; accept झाल्यावरच खरे पोर्ट व्यापते
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // क्लायंट त्याच address वर दोन लिंक्स bind करते आणि सर्व्हरच्या actual address वर सममित दोन paths तयार करते
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // एक ordered high-speed stream उघडते; transmit करून त्यानंतर FIN सह write दिशा close करते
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
    println!("{} बाइट्स मिळाले", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

संपूर्ण code [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs) पहा.

### `SlabPage` आणि `LocalSlabPool`

`SlabPage` हे thread-local arena मधून येणारे reusable पेज आहे; `SLAB_CAP` 2 KiB आहे. ते `mpath_link::OwnedBuf` implement करते आणि header cursor वापरून reserved space नोंदवते:

- `clear` / `copy_from` / `try_copy_from`: समान memory block पुन्हा वापरून content rewrite करते.
- `reserve_head` / `advance` / `unadvance`: लिंकवर in-place header जोडणे, काढणे — payload move न करता.
- `prepare_for_rx` / `prepare_len`: receive आधी length आणि writable range तयार करते.

`LocalSlabPool::new(prealloc)` आधीच arena पूर्व-वाटप करते, `take` डीफॉल्ट पान घेते, `take_for(cap)` `cap` सामावून घेऊ शकणारे सर्वात लहान पान घेते, `SlabPage` `Drop` होताच लगेच पूलमध्ये परत होते, `trim_idle_rss` निष्क्रिय असताना भौतिक पाने सिस्टमला परत करते.

### UDP आणि TCP कॅरियर

`HioUdpLink` एका tuned UDP socket ला wrap करते; `AsyncLink<SlabPage>` implement करते:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: single socket किंवा sequential port pool.
- `bind_reuse_port`: multi-core workers ला समान port share करतो; kernel ला per-flow distribute करण्यासाठी देतो.
- Constructor वर GSO आणि Linux `UDP_GRO` detect करते; `with_mtu` announced path MTU override करते.
- `set_ttl` IPv4 TTL किंवा IPv6 hop count set करते; `set_ecn` outbound ECN marking switch करते.

`TcpLink` हा `[u16_be लांबी | पेलोड]` फ्रेमिंग असलेली विश्वसनीय स्ट्रीम प्रदान करतो; `LinkCaps::RELIABLE_STREAM` घोषित करून, 2-बाइट रिझर्व्ह्ड हेडर आणि झिरो-कॉपी `BytesMut` बफर अॅडॅप्टेशनद्वारे फ्रेम-आधारित पाठवणी-प्राप्ती समर्थित करतो (तसेच नियंत्रित `BytesMut` फ्रेम थेट कापून काढण्यासाठी `recv_frame_bytes_mut` देखील देतो). `connect` कनेक्शन तयार करतो, `connect_reuse` आणि `sim_open_reuse` TCP सिम्युलटेनियस ओपनला समर्थन देतात, `TcpListener::bind` आणि `accept` कनेक्शन स्वीकारतात. `TcpError` आणि `TcpResult` त्रुटींचा सारांश देतात.

### `HioMpConn` आणि `HioMpListener`

`HioMpConn` हे single-session connection handle आहे; नीवळ reactor close होईपर्यंत चालू राहते:

- `connect(link_li, peer_addr_li, cfg)`: क्लायंट dial करते; paths `(link, peer_addr)` pairs ने तयार होतात.
- `listen(link_li, cfg)`: सर्व्हर bound लिंक्सवर session तयार करते.
- `from_punched(role, path_li, cfg)`: punch मधून मिळालेली `PunchedPath` direct वापरतो; local आणि remote one-to-one ठेवतो.
- `handle()`: cross-core worker साठी `&MpShardHandle` मिळवते.
- `local_addr_li()`: नीवळ लिंक bound address.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: चालू session मध्ये hot path जोडते.
- `path_delivered_li()` / `path_rx_byte_li()`: प्रत्येक पथावर acked / RX बाइट्सची संचयी माहिती.
- `telemetry()`: नॉन-ओनिंग टेलिमेट्री वाचन हँडल.
- `into_handle()`: handle consume करते; `MpShardHandle` घेऊन cross-thread move करते.

`HioMpListener::plan(addr, port_cnt, cfg)` फक्त binding plan नोंदवतो; `accept` करताना hio runtime मध्ये port bind करून server-side `HioMpConn<HioUdpLink>` परत देतो; `plan_addr_li` दिलेल्या address reuse करू शकतो.

### शेअर्ड सेशन्स हँडल `MpSessionHandle`

`HioMpConn` आणि `MuxSessionHandle` दोन्ही `Deref` वापरून `MpSessionHandle` reuse करतात; stream, datagram, handshake आणि stats methods एकदाच implement होतात:

- `open_stream` / `send` / `recv`: reliable stream.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: अविश्वसनीय डेटाग्राम.
- `close`: graceful close.
- `wait_established` / `is_established`: handshake पूर्ण होण्याची प्रतीक्षा किंवा तपास.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: stats आणि path snapshot.
- `handle()`: `MpShardHandle` मिळवते.

### `MpShardHandle`

Cross-core coroutines आणि reactor मधला bound handle; `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, datagram send/receive आणि `close` समर्थन. ते `Rc<RefCell<_>>` session state ला reactor thread बाहेर नेण्यापासून टाळते.

### `HioMpMux` आणि `MuxSessionHandle`

`HioMpMux` obfuscated session ID ने shared UDP port आणि एक TCP listen port reuse करते:

- `new(udp_li, tcp_listener_li)`: single-threaded multiplexer start करते.
- `register(key, cfg)`: `ObfsKey` ने session register करते; `MuxSessionHandle` परत देते.
- `attach_udp_link` / `attach_tcp_link`: roaming किंवा fallback कॅरियर existing session ला attach करते.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: व्यवस्थापन-पृष्ठ प्रश्न.
- `send_punch`: shared UDP socket मधून obfuscated punch probe packet पाठवतो.
- `dial_mux_tcp`: peer shared TCP listen port कडे dial करून auth पूर्ण करते.

`MuxSessionHandle` हे `HioMpMux` मध्ये register केलेले single-session handle आहे:

- `session_id()`: register केलेला session क्रमांक.
- `path_cnt()`: multiplexer द्वारे नोंद केलेली current path संख्या.
- उरलेले stream, datagram, handshake आणि stats methods `Deref` वापरून `MpSessionHandle` reuse करतात.

`mux_driver_cfg`, `mux_runtime_builder` आणि `tcp_rx_cap` server-side उचलेली configuration देतात.

### Punch होस्ट

`HioPunchHost` [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) च्या `PunchHost` implement करते; UDP binding, port pool, TCP simultaneous open, sleep आणि clock देतो — punch strategies real sockets वर direct चालू शकतात.

`ObfsPunchHost::new(key, dir_client)` त्यावर [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) ची एक layer पसरवतो; सर्व punch strategies obfuscated links वर transparent चालू शकतात; `new_aead256` directional AES-256-GCM key वापरतो.

### संबंधित crates

- [hio](https://atomgit.com/net3/hio): नीवळ completion-based async runtime आणि sockets.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): मल्टीपाथ प्रोटोकॉल स्टेट मशीन.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): लिंक abstraction आणि buffer traits.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): obfuscation आणि AEAD wrapping.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): punch strategies आणि coordination.

## प्रदर्शन मूल्यांकन तपशील

${ ./bench/detail.md }
