# hio-ৰ ভিত্তিত বহু-পথ ট্ৰেন্সপ'ৰ্টেচন এডাপ্টেশন স্তৰ

`mpath-hio`-ই sans-I/O-ৰ [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) ছেছনকলক [hio](https://atomgit.com/net3/hio) ৰাণ্ডটাইমত সংযোগ কৰে।

এটা ৰিয়েক্টৰ টাছে ছেছনৰ অৱস্থা ধৰি ৰাখে, কিছুমান প্ৰেৰণ/গ্ৰহণ টাছে তলৰ স্তৰৰ লিংক চলায়, ক্ৰস-থ্ৰেড কলৰে বান্ধনিবদ্ধ ছ্টেচ হেণ্ডেলৰ জৰিয়তে ৰিয়েক্টৰৰ সৈতে যোগাযোগ কৰে। এই ক্ৰেটবোৰে কেৱল এডাপ্টেশন কৰে: জেৰ-ক'পাই পেজ পুল, UDP/TCP কাৰিয়াৰ, শ্বেৰেড প'ৰ্ট মাল্টিপ্লেক্সিং আৰু পিঞ্চ হ'ষ্ট, hio-ৰ ৰাণ্ডটাইম আৰু চিডিউলিং পুনঃত্যাৰ নকৰে।

## প্ৰফৰ্মেন্স তুলনা

${ ./bench/overview.md }

## প্ৰয়োগ আৰু ইণ্টাৰফেচ

```rust
//! hio ৰাণ্ডটাইমত দুটা লিংকৰ UDP বহু-পথ ছেছন স্থাপন কৰি এটা ষ্ট্ৰিম প্ৰেৰণ কৰাৰ দৃষ্টান্ত।

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // ছাৰ্ভাৰে প'ৰ্ট 0-ত দুটা UDP লিংক বাইণ্ড কৰে, accept-ৰ পিছতহে সঁচাকৈ প'ৰ্ট গ্ৰহণ হয়
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // ক্লেণ্টে একে ঠিকনাত দুটা লিংক বাইণ্ড কৰে, আৰু ছাৰ্ভাৰৰ প্ৰকৃত ঠিকনাৰে পৰস্পৰিক দুটা পথ স্থাপন কৰে
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // এটা অনুক্ৰম-প্ৰৱাহী উচ্চ-গতি ষ্ট্ৰিম খোলে, প্ৰেৰণৰ পিছত তৎক্ষণাৎ FIN-ৰে লিখ-দিশ বন্ধ কৰে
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
    println!("{} বাইট পোৱা গ'ল", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

সম্পূৰ্ণ কোডটো [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs) মিলিব।

### `SlabPage` আৰু `LocalSlabPool`

`SlabPage` হৈছে থ্ৰেড-স্থানীয় অাৰেনাৰ পৰা পুনঃব্যৱহাৰযোগ্য পেজ, `SLAB_CAP` 2 KiB। ই `mpath_link::OwnedBuf` অনুসৰণ কৰে, আৰু হেড কাৰ্সাৰে সংৰক্ষিত স্থান ৰেক'ৰ্ড কৰে:

- `clear` / `copy_from` / `try_copy_from`: একেটা মেম'ৰি ব্লক পুনঃব্যৱহাৰ কৰি মূৰ্য পুনঃলিখি।
- `reserve_head` / `advance` / `unadvance`: লিংকত স্থানীয়ভাৱে হেড যোগ/স্বাধীন, পেলোৱা স্থানান্তৰ নকৰি।
- `prepare_for_rx` / `prepare_len`: গ্ৰহণৰ আগতে দৈৰ্ঘ্য আৰু লেখাযোগ্য অন্তৰাল সজাই।

`LocalSlabPool::new(prealloc)`-ই অাৰেনা পূৰ্ব-প্ৰণয়ন কৰে, `take`-ই ডিফল্ট পেজ লয়, `take_for(cap)`-ই `cap` ধৰিব পৰা সৰ্বনিম্ন পেজ লয়, `SlabPage` `Drop`-ৰে পলি পুললৈ তৎক্ষণাৎ ঘূৰাই, `trim_idle_rss` অবসৰত ভৌত পেজ প্ৰ'ণীলৈ ঘূৰাই দিয়ে।

### UDP আৰু TCP কাৰিয়াৰ

`HioUdpLink`-এ এটা সমন্বয় কৰা UDP সকেট ৰন্ধি ৰাখে, `AsyncLink<SlabPage>` অনুসৰণ কৰে:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: এটা সকেট বা ক্ৰমগত প'ৰ্ট পুল।
- `bind_reuse_port`: বহু-কোৰে ৱ'ৰ্কাৰে একেটা প'ৰ্ট শ্বেৰ কৰে, কোৰ্নেলৈ ষ্ট্ৰিম অনুসৰি বিতৰণ কৰা হয়।
- সৃষ্টিৰ সময়ত GSO আৰু Linux `UDP_GRO` চিনাক্ত কৰা হয়; `with_mtu`-ই ঘোষণা কৰা পথ MTU অধিকৰণ কৰে।
- `set_ttl`-ই IPv4 TTL বা IPv6 হ'প-ক'ণিকা প্ৰতিষ্ঠা কৰে, `set_ecn`-ই বাহিৰ-মুখী ECN চিন সলনি কৰে।

`TcpLink`-এ `[u16_be দৈৰ্ঘ্য | পেলোৱা]` ফ্ৰেমিংযুক্ত সৰ্কপ ষ্ট্ৰিম প্ৰদান কৰে, `LinkCaps::RELIABLE_STREAM` ঘোষণা কৰে আৰু 2-বাইট সংৰক্ষিত হেড আৰু জেৰ-ক'পাই `BytesMut` অনুকূলন বাফাৰৰে ফ্ৰেমিং প্ৰেৰণ/গ্ৰহণ সহায় কৰে (পৃথকভাৱে `recv_frame_bytes_mut`-এ পোনপটীয়াকৈ নিয়ন্ত্ৰিত `BytesMut` ফ্ৰেম কেটাউট কৰে)। `connect`-ই লিংক স্থাপন কৰে, `connect_reuse` আৰু `sim_open_reuse`-ই TCP সৈমতে-খোলা সহায় কৰে, `TcpListener::bind` আৰু `accept`-এ সংযোগ গ্ৰহণ কৰে। `TcpError` আৰু `TcpResult`-এ ত্ৰুটি সংকলন কৰে।

### `HioMpConn` আৰু `HioMpListener`

`HioMpConn` হৈছে এক-ছেছন সংযোগ হেণ্ডেল, তলৰ স্তৰৰ ৰিয়েক্টৰ বন্ধলৈকে চলি থাকে:

- `connect(link_li, peer_addr_li, cfg)`: ক্লেণ্টে কল কৰে, পথ `(link, peer_addr)` য'ৰীয়াভাৱে স্থাপন হয়।
- `listen(link_li, cfg)`: ছাৰ্ভাৰে বাইণ্ড কৰা লিংকত ছেছন স্থাপন কৰে।
- `from_punched(role, path_li, cfg)`: পিঞ্চৰ পৰা পোৱা `PunchedPath` পোনপটীয়াকৈ ব্যৱহাৰ কৰে, স্থানীয় আৰু দূৰবৰ্তীৰ এক-টক-এক সংশ্লেষণ ৰক্ষা কৰে।
- `handle()`: ক্ৰস-কোৰে ৱ'ৰ্কাৰৰ `&MpShardHandle` গ্ৰহণ কৰে।
- `local_addr_li()`: তলৰ স্তৰৰ লিংকৰ বাইণ্ড ঠিকনা।
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: চলিত ছেছনত গৰম-যোগ পথ।
- `path_delivered_li()` / `path_rx_byte_li()`: পথ প্ৰতি অ্যা'কেড / RX বাইট সমষ্টি।
- `telemetry()`: ন-মালিকত্ব telemetry পঠন হেণ্ডেল।
- `into_handle()`: হেণ্ডেল সঁগীয়া কৰে, ক্ৰস-থ্ৰেড স্থানান্তৰৰ বাবে `MpShardHandle` লৈ যায়।

`HioMpListener::plan(addr, port_cnt, cfg)`-ই কেৱল বাইণ্ড পৰিকল্পনা ৰেক'ৰ্ড কৰে, `accept`-ৰ সময়ত hio ৰাণ্ডটাইমৰ ভিতৰত প'ৰ্ট বাইণ্ড কৰি ছাৰ্ভাৰ `HioMpConn<HioUdpLink>` ঘূৰাই দিয়ে; `plan_addr_li`-ই নিৰ্দিষ্ট ঠিকনা পুনঃব্যৱহাৰ কৰিব পাৰে।

### শ্বেৰেড ছেছন হেণ্ডেল `MpSessionHandle`

`HioMpConn` আৰু `MuxSessionHandle` দুয়ো `Deref`-ৰ জৰিয়তে `MpSessionHandle` পুনঃব্যৱহাৰ কৰে, ষ্ট্ৰিম, ডেটাগ্ৰাম, হেণ্ডশেক আৰু তথ্যাসংগ্ৰহ নিয়ম কেৱল এটােৰেই ত্যাৰ কৰা হয়:

- `open_stream` / `send` / `recv`: সৰ্কপ ষ্ট্ৰিম।
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: অ-সৰ্কপ ডেটাগ্ৰাম।
- `close`: মৰিয়াসং বন্ধ।
- `wait_established` / `is_established`：হেণ্ডশেক সম্পূৰ্ণ হোৱালৈ অপেক্ষা কৰা বা সেয়া পৰীক্ষা কৰা।
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`：পৰিসংখ্যা আৰু পাথৰ স্নেপশট।
- `handle()`：`MpShardHandle` লাভ কৰা।

### `MpShardHandle`

কোৰ-পাৰ কৰিয়েট আৰু reactor-ৰ মাজৰ সীমাবদ্ধ হেণ্ডল, যিয়ে `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, ডেটাগ্ৰাম প্ৰেৰণ-গ্ৰহণ আৰু `close` সমৰ্থন কৰে। ই `Rc<RefCell<_>>` ছেশ্যন-অৱস্থাক reactor থ্ৰেডৰ বাহিৰলৈ লৈ যোৱাৰ পৰা ৰোধ কৰে।

### `HioMpMux` আৰু `MuxSessionHandle`

`HioMpMux`-এ গোপনীয়কৃত ছেশ্যন ID অনুসৰি শ্বেয়াৰ্ড UDP প'ৰ্ট আৰু এটা TCP লিছেনিং প'ৰ্ট পুনঃব্যৱহাৰ কৰে:

- `new(udp_li, tcp_listener_li)`: এটা একক-থ্ৰেড মাল্টিপ্লেক্সাৰ আৰম্ভ কৰা।
- `register(key, cfg)`:`ObfsKey`-ৰ সহায়ত ছেশ্যন ৰেজিষ্টাৰ কৰি `MuxSessionHandle` ঘূৰাই দিয়া।
- `attach_udp_link` / `attach_tcp_link`：ৰোমিং বা ফেলবেক কেৰিয়াৰক পূৰ্বৰ পৰা থকা ছেশ্যনৰ সৈতে সংযুক্ত কৰা।
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`：পৰিচালনামূলক পৰীক্ষা।
- `send_punch`：শ্বেয়াৰ্ড UDP socket-ৰ পৰা গোপনীয়কৃত পাঞ্চিং প্ৰ'ব পেকেট প্ৰেৰণ কৰা।
- `dial_mux_tcp`：প্ৰতিপক্ষৰ শ্বেয়াৰ্ড TCP লিছেনিং প'ৰ্টলৈ ডায়েল কৰি প্ৰমাণীকৰণ সম্পূৰ্ণ কৰা।

`MuxSessionHandle` হৈছে `HioMpMux`-ৰ ভিতৰত ৰেজিষ্টাৰ কৰা একক-ছেশ্যন হেণ্ডল:

- `session_id()`：ৰেজিষ্টাৰ কৰা ছেশ্যনৰ নম্বৰ।
- `path_cnt()`：মাল্টিপ্লেক্সাৰৰ জৰিয়তে ৰেজিষ্টাৰ কৰা বৰ্তমানৰ পাথৰ সংখ্যা।
- বাকী ষ্ট্ৰীম, ডেটাগ্ৰাম, হেণ্ডশেক আৰু পৰিসংখ্যা পদ্ধতিসমূহে `Deref`-ৰ জৰিয়তে `MpSessionHandle` পুনঃব্যৱহাৰ কৰে।

`mux_driver_cfg`, `mux_runtime_builder` আৰু `tcp_rx_cap`-এ ছাৰ্ভাৰৰ বাবে পৰামৰ্শ দিয়া কনফিগাৰেচন প্ৰদান কৰে।

### পাঞ্চিং হোষ্ট

`HioPunchHost`-এ [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)-ৰ `PunchHost` বাস্তৱায়ন কৰে আৰু UDP বাইণ্ডিং, প'ৰ্ট পুল, একে সময়তে TCP খোলা, নিদ্ৰা আৰু ক্লক প্ৰদান কৰে, যাৰ ফলত পাঞ্চিং নীতিসমূহ প্ৰত্যক্ষভাৱে বাস্তৱ socket-ত চলাব পাৰি।

`ObfsPunchHost::new(key, dir_client)`-এ ইয়াৰ ওপৰত আৰু [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)-ৰ এটা স্তৰ পেক কৰে, যাৰ ফলত সকলো পাঞ্চিং নীতি গোপনীয়কৃত লিংকত স্বচ্ছভাৱে চলে; `new_aead256`-এ দিশ-নিৰ্ভৰশীল AES-256-GCM কী ব্যৱহাৰ কৰে।

### সংশ্লিষ্ট crate

- [hio](https://atomgit.com/net3/hio)：নিম্নস্তৰৰ কম্প্লিটনেচন-ভিত্তিক এছিংক্ৰনাছ ৰানটাইম আৰু socket।
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：মাল্টিপাথ প্ৰ'ট'কলৰ স্টেট মেচিন।
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：লিংক এবষ্ট্ৰেকচন আৰু বাফাৰিং trait।
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)：গোপনীয়কৰণ আৰু AEAD পেকেজিং।
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：পাঞ্চিং নীতি আৰু সমন্বয়।

## কাৰ্যক্ষমতা মূল্যাবনৰ বিৱৰণী

${ ./bench/detail.md }
