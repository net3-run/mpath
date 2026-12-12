# hio-ভিত্তিক মাল্টিপাথ ট্রান্সমিশন অ্যাডাপ্টেশন লেয়ার

`mpath-hio` স্যান্স-I/O-এর [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) সেশনকে [hio](https://atomgit.com/net3/hio) রানটাইমের সঙ্গে সংযুক্ত করে।

একটি রিঅ্যাক্টর টাস্ক সেশনের অবস্থা ধারণ করে, কয়েকটি পাঠানো-গ্রহণ টাস্ক নিম্নস্তরের লিংক চালায়; থ্রেড-জুড়ে কলকারীরা সীমাবদ্ধ শেয়ার্ড ফ্র্যাগমেন্ট হ্যান্ডলের মাধ্যমে রিঅ্যাক্টরের সঙ্গে যোগাযোগ করে। এই ক্রেটটি শুধু অ্যাডাপ্টেশন করে: জিরো-কপি পেজ পুল, UDP/TCP ক্যারিয়ার, শেয়ার্ড পোর্ট মাল্টিপ্লেক্সিং এবং পাথ-হোলিং হোস্ট; এটি hio-এর রানটাইম ও শিডিউলিং পুনরায় বাস্তবায়ন করে না।

## কর্মদক্ষতার তুলনা

${ ./bench/overview.md }

## ব্যবহার ও ইন্টারফেস

```rust
//! hio রানটাইমে ডুয়াল-লিংক UDP মাল্টিপাথ সেশন স্থাপন করে একটি স্ট্রিম পাঠানোর উদাহরণ।

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // সার্ভার পোর্ট 0-তে দুটি UDP লিংক বাইন্ড করে; accept হওয়ার পরই পোর্টটি প্রকৃতপক্ষে দখল করে।
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // ক্লায়েন্ট একই ঠিকানায় দুটি লিংক বাইন্ড করে এবং সার্ভারের প্রকৃত ঠিকানা ব্যবহার করে প্রতিসম দুটি পাথ স্থাপন করে।
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // একটি ক্রমবদ্ধ উচ্চগতির স্ট্রিম খুলে, পাঠানোর পরই লেখার দিকটি FIN সহ বন্ধ করে।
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
    println!("{} বাইট পাওয়া গেছে", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

সম্পূর্ণ কোড দেখুন [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs)।

### `SlabPage` ও `LocalSlabPool`

`SlabPage` হলো থ্রেড-লোকাল অ্যারেনা থেকে পুনর্ব্যবহারযোগ্য পেজ; `SLAB_CAP` হলো 2 KiB। এটি `mpath_link::OwnedBuf` বাস্তবায়ন করে এবং হেডার কার্সর দিয়ে রিজার্ভ করা স্থান নথিভুক্ত করে:

- `clear` / `copy_from` / `try_copy_from`: একই মেমরি ব্লক পুনর্ব্যবহার করে বিষয়বস্তু পুনর্লিখন করে।
- `reserve_head` / `advance` / `unadvance`: লিংকেই হেড যোগ বা অপসারণ করে, লোড স্থানান্তর করে না।
- `prepare_for_rx` / `prepare_len`: গ্রহণের আগে দৈর্ঘ্য ও লেখার উপযোগী পরিসর প্রস্তুত করে।

`LocalSlabPool::new(prealloc)` অ্যারেনা প্রিঅ্যালোকেট করে; `take` ডিফল্ট পেজ নেয়, `take_for(cap)` `cap` ধারণ করতে সক্ষম সর্বনিম্ন পেজ নেয়; `SlabPage` `Drop` হওয়ার সঙ্গে সঙ্গেই পুলে ফেরত যায়, আর `trim_idle_rss` নিষ্ক্রিয় অবস্থায় ফিজিক্যাল পেজগুলো সিস্টেমে ফেরত দেয়।

### UDP ও TCP ক্যারিয়ার

`HioUdpLink` একটি টিউন করা UDP socket-কে প্যাকেজ করে এবং `AsyncLink<SlabPage>` বাস্তবায়ন করে:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: একটি socket বা ক্রমিক পোর্ট পুল।
- `bind_reuse_port`: একই পোর্ট একাধিক কোরের ওয়ার্কারের মধ্যে শেয়ার করে, বণ্টন কর্নেলের ওপর নির্ভর করে প্রতিটি স্ট্রিম অনুযায়ী করা হয়।
- নির্মাণের সময় GSO এবং Linux-এর `UDP_GRO` শনাক্ত করে; `with_mtu` প্রচারিত পাথ MTU ওভাররাইট করে।
- `set_ttl` IPv4 TTL বা IPv6 হপ কাউন্ট সেট করে, আর `set_ecn` আউটগোয়িং ECN মার্কিং পরিবর্তন করে।

`TcpLink` `[u16_be দৈর্ঘ্য | পেলোড]` ফ্রেমযুক্ত নির্ভরযোগ্য স্ট্রিম সরবরাহ করে, `LinkCaps::RELIABLE_STREAM` ঘোষণা করে এবং 2-বাইট রিজার্ভ হেডার ও জিরো-কপি `BytesMut` বাফার অ্যাডাপ্টেশনের মাধ্যমে ফ্রেমযুক্ত পাঠানো-গ্রহণ সমর্থন করে (এছাড়া `recv_frame_bytes_mut` সরাসরি নিয়ন্ত্রণযোগ্য `BytesMut` ফ্রেম কেটে বের করে)। `connect` সংযোগ স্থাপন করে, `connect_reuse` ও `sim_open_reuse` একই সঙ্গে TCP সংযোগ খোলার সমর্থন দেয়, আর `TcpListener::bind` ও `accept` সংযোগ গ্রহণ করে। `TcpError` ও `TcpResult` ত্রুটিগুলো একত্র করে।

### `HioMpConn` ও `HioMpListener`

`HioMpConn` হলো একটি সেশনের সংযোগ হ্যান্ডল; নিম্নস্তরের রিঅ্যাক্টর বন্ধ না হওয়া পর্যন্ত চলতে থাকে:

- `connect(link_li, peer_addr_li, cfg)`: ক্লায়েন্ট ডায়াল করে; পাথগুলো `(link, peer_addr)` জোড়া অনুযায়ী স্থাপিত হয়।
- `listen(link_li, cfg)`: সার্ভার ইতিমধ্যে বাইন্ড করা লিংকে সেশন তৈরি করে।
- `from_punched(role, path_li, cfg)`: পাথ-হোলিংয়ের ফলে পাওয়া `PunchedPath` সরাসরি ব্যবহার করে, স্থানীয় ও রিমোট পাথের এক-এক সম্পর্ক বজায় রাখে।
- `handle()`: ক্রস-কোর ওয়ার্কারের জন্য `&MpShardHandle` পায়।
- `local_addr_li()`: নিম্নস্তরের লিংকের বাইন্ড করা ঠিকানা।
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: চলমান সেশনে গরম অ্যাড করে পাথ যোগ করে।
- `path_delivered_li()` / `path_rx_byte_li()`: প্রতিটি পাথের জন্য acked / RX বাইট সঞ্চয় করে।
- `telemetry()`: telemetry না ধারণ করে পড়ার হ্যান্ডল।
- `into_handle()`: হ্যান্ডলটি কনজ্যুম করে `MpShardHandle` নিয়ে যায়, যাতে থ্রেড-জুড়ে স্থানান্তর করা যায়।

`HioMpListener::plan(addr, port_cnt, cfg)` শুধু বাইন্ডিং পরিকল্পনা নথিভুক্ত করে; `accept` করার সময় hio রানটাইমের ভেতরে পোর্ট বাইন্ড করে সার্ভারের `HioMpConn<HioUdpLink>` ফেরত দেয়; `plan_addr_li` নির্দিষ্ট ঠিকানা পুনর্ব্যবহার করতে পারে।

### শেয়ার্ড সেশন হ্যান্ডল `MpSessionHandle`

`HioMpConn` ও `MuxSessionHandle` উভয়ই `Deref`-এর মাধ্যমে `MpSessionHandle` পুনর্ব্যবহার করে; স্ট্রিম, ডেটাগ্রাম, হ্যান্ডশেক ও পরিসংখ্যান-সংক্রান্ত পদ্ধতি শুধু একবার বাস্তবায়ন করা হয়েছে:

- `open_stream` / `send` / `recv`: নির্ভরযোগ্য স্ট্রিম।
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: অনির্ভরযোগ্য ডেটাগ্রাম।
- `close`: সৌজন্যপূর্ণভাবে বন্ধ করে।
- `wait_established` / `is_established` : হ্যান্ডশেক সম্পন্ন হওয়া অপেক্ষা করা বা তা যাচাই করা।
- `stats` / `srtt` / `last_recv_at` / `path_stat_into` : পরিসংখ্যান ও পাথ স্ন্যাপশট।
- `handle()` : `MpShardHandle` প্রাপ্ত করা।

### `MpShardHandle`

কোর-অতিক্রমী কোরুটিন ও reactor-এর মধ্যকার সীমাবদ্ধ হ্যান্ডল, যা `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, ডেটাগ্রাম পাঠানো-নেওয়া এবং `close` সমর্থন করে। এটি `Rc<RefCell<_>>` সেশন-স্টেটকে reactor থ্রেডের বাইরে নিয়ে যাওয়া এড়ায়।

### `HioMpMux` ও `MuxSessionHandle`

`HioMpMux` গোপনীকৃত সেশন ID অনুযায়ী শেয়ার্ড UDP পোর্ট ও একটি TCP লিসেনিং পোর্ট পুনঃব্যবহার করে:

- `new(udp_li, tcp_listener_li)` : একক-থ্রেড মাল্টিপ্লেক্সার চালু করা।
- `register(key, cfg)` : `ObfsKey` দিয়ে সেশন নিবন্ধন করে `MuxSessionHandle` ফেরত দেয়।
- `attach_udp_link` / `attach_tcp_link` : রোমিং বা ফলব্যাক ক্যারিয়ারকে বিদ্যমান সেশনে সংযুক্ত করা।
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li` : ব্যবস্থাপনা-সম্পর্কিত কোয়েরি।
- `send_punch` : শেয়ার্ড UDP socket থেকে গোপনীকৃত পাঞ্চিং প্রোব প্যাকেট প্রেরণ।
- `dial_mux_tcp` : পার্শ্ববর্তী পক্ষের শেয়ার্ড TCP লিসেনিং পোর্টে ডায়াল করে প্রমাণীকরণ সম্পন্ন করা।

`MuxSessionHandle` হলো `HioMpMux`-এ নিবন্ধিত একক সেশনের হ্যান্ডল:

- `session_id()` : নিবন্ধিত সেশনের নম্বর।
- `path_cnt()` : মাল্টিপ্লেক্সারের মাধ্যমে নিবন্ধিত বর্তমান পাথের সংখ্যা।
- অবশিষ্ট স্ট্রিম, ডেটাগ্রাম, হ্যান্ডশেক ও পরিসংখ্যান-সংক্রান্ত পদ্ধতিগুলো `Deref`-এর মাধ্যমে `MpSessionHandle` পুনঃব্যবহার করে।

`mux_driver_cfg`, `mux_runtime_builder` এবং `tcp_rx_cap` সার্ভার-পক্ষের সুপারিশকৃত কনফিগারেশন প্রদান করে।

### পাঞ্চিং হোস্ট

`HioPunchHost` [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)-এর `PunchHost` বাস্তবায়ন করে; UDP বাইন্ডিং, পোর্ট পুল, TCP সিমুলটানিউস ওপেন, স্লিপিং ও ক্লক প্রদান করে—ফলে পাঞ্চিং কৌশল সরাসরি বাস্তব socket-এ চালাতে পারে।

`ObfsPunchHost::new(key, dir_client)` এর ওপর আরও একটি [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) স্তর যুক্ত করে, যাতে সব পাঞ্চিং কৌশল গোপনীকৃত লিংকে স্বচ্ছভাবে কাজ করে; `new_aead256` দিকনির্দেশিত AES-256-GCM কী ব্যবহার করে।

### সংশ্লিষ্ট crate

- [hio](https://atomgit.com/net3/hio) : নিম্নস্তরের কমপ্লিশন-ভিত্তিক অ্যাসিঙ্ক রানটাইম ও socket।
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) : মাল্টিপাথ প্রোটোকলের স্টেট মেশিন।
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) : লিংক অ্যাবস্ট্র্যাকশন ও বাফারিং trait।
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) : গোপনীকরণ ও AEAD প্যাকেজিং।
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) : পাঞ্চিং কৌশল ও সমন্বয়।

## কর্মদক্ষতা মূল্যায়নের বিস্তারিত

${ ./bench/detail.md }
