# hio-ଆଧାରିତ ବହୁପଥ ସଂବହନ ଅଡାପ୍ଟେସନ୍ ସ୍ତର

`mpath-hio` sans-I/O ର [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) ସେସନ୍‌କୁ [hio](https://atomgit.com/net3/hio) ରଣ୍ଟାଇମ୍‌ରେ ସଂଯୋଗ କରେ।

ଗୋଟିଏ ରିଆକ୍ଟର୍ ତାସ୍କ ସେସନ୍ ଅବସ୍ଥା ରଖେ, କିଛି ପଠାକ-ପ୍ରାପ୍ତ ତାସ୍କ ତଳ-ସ୍ତର ଲିଙ୍କ ଚାଲିଏ, କ୍ରସ୍-ଥ୍ରେଡ୍ କଲରମାନେ ସୀମାବଦ୍ଧ ଶାର୍ଡ ହ୍ୟାଣ୍ଡଲ୍ ଦ୍ୱାରା ରିଆକ୍ଟର୍‌ ସହ ସମ୍ପର୍କ ସ୍ଥାପନ କରନ୍ତି। ଏହି crate କେବଳ ଅଡାପ୍ଟେସନ୍ କରେ: ଜିରୋ-କପ୍ ପେଜ ପୁଲ, UDP/TCP କାରିଅର୍, ସେଆର୍ଡ ପର୍ଟ ମଲ୍ଟିପ୍ଲେକ୍ସିଂ ଓ ପanch ହୋଷ୍ଟ, hio ର ରଣ୍ଟାଇମ୍ ଓ ସ୍ଚେଜ୍ୟୁଲିଂ ପୁନରାବୃତ୍ତି କରେ ନାହିଁ।

## ପ୍ରଦର୍ଶନ ତୁଳନା

${ ./bench/overview.md }

## ବ୍ୟବହାର ଓ ଇଣ୍ଟରଫେସ୍

```rust
//! hio ରଣ୍ଟାଇମ୍‌ରେ ଦ୍ୱି-ଲିଙ୍କ UDP ବହୁପଥ ସେସନ୍ ସ୍ଥାପନ କରି ଗୋଟିଏ ଷ୍ଟ୍ରିମ୍ ସଂବହନ କରିବାର ଉଦାହରଣ।

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // ସର୍ଭର ପର୍ଟ 0 ରେ ଦୁଇଟି UDP ଲିଙ୍କ ବାଣ୍ଡ କରେ, accept ପରେ ହିଁ ପ୍ରକୃତରେ ପର୍ଟ ଅସ୍ତ୍ରାୟ ହୁଏ
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // କ୍ଲାଇଏଣ୍ଟ ସମାନ ଆଦ୍ରେସ୍‌ରେ ଦୁଇଟି ଲିଙ୍କ ବାଣ୍ଡ କରେ, ଏବଂ ସର୍ଭରର ପ୍ରକୃତ ଆଦ୍ରେସ୍ ଦ୍ୱାରା ସମମିତ ଦୁଇଟି ପଥ ସ୍ଥାପନ କରେ
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // ଗୋଟିଏ କ୍ରମବାଧୀତ ଉଚ୍ଚ-ଗତି ଷ୍ଟ୍ରିମ୍ ଖୋଲେ, ପଠାଇବା ପରେ ତୁରନ୍ତ FIN ସହ ଲେଖା ଦିଗ ବନ୍ଦ କରେ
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
    println!("{} ବାଇଟ୍ ପ୍ରାପ୍ତ", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

ସମ୍ପୂର୍ଣ୍ଣ କୋଡ୍ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs) ରେ ଅଛି।

### `SlabPage` ଓ `LocalSlabPool`

`SlabPage` ହେଉଛି ଥ୍ରେଡ୍-ଲୋକାଲ୍ ଆରେନାରୁ ମିଳୁଥିବା ପୁନର୍ବ୍ୟବହାରଯୋଗ୍ୟ ପେଜ, `SLAB_CAP` 2 KiB ଅଟେ। ଏହା `mpath_link::OwnedBuf` ଅବଲମ୍ବନ କରେ ଓ ଗୋଡ଼ କୁର୍ସର୍ ଦ୍ୱାରା ସଂରକ୍ଷିତ ସ୍ଥାନ ନେଇ ରଖେ:

- `clear` / `copy_from` / `try_copy_from`: ସମାନ ମେମୋରୀ ବ୍ଲକ୍‌ରେ ପୁଣି ଲେଖାଯାଏ।
- `reserve_head` / `advance` / `unadvance`: ଲିଙ୍କ ଉପରେ ସ୍ଥାନାନ୍ତର ନକରି ସ୍ଥାନରେ ଗୋଡ଼ ଯୋଡ଼ିବା, ଗୋଡ଼ କାଢ଼ିବା, ପେଲୋଡ୍ ସ୍ଥାନାନ୍ତର ନହୁଏ।
- `prepare_for_rx` / `prepare_len`: ପ୍ରାପ୍ତ ପୂର୍ବରୁ ଦୈର୍ଘ୍ୟ ଓ ଲେଖନୀୟ ଅଞ୍ଚଳ ସଜ୍ଜିତ କରାଯାଏ।

`LocalSlabPool::new(prealloc)` arena ପ୍ରାକ୍-ଆବଣ୍ଟନ କରେ, `take` ଡିଫଲ୍ଟ ପୃଷ୍ଠା ନେଇଥାଏ, `take_for(cap)` `cap` ଧରିପାରୁଥିବା ସର୍ବନିମ୍ନ ପୃଷ୍ଠା ନେଇଥାଏ, `SlabPage` `Drop` ସହିତ ସଙ୍ଗେ ସଙ୍ଗେ ପୁଲକୁ ଫେରିଯାଏ, `trim_idle_rss` ନିଷ୍କ୍ରିୟ ସମୟରେ ଭୌତିକ ପୃଷ୍ଠାଗୁଡ଼ିକୁ ସିଷ୍ଟମକୁ ଫେରାଇଦିଏ।

### UDP ଓ TCP କାରିଅର୍

`HioUdpLink` ଏକ ସୁଧାରିତ UDP ସକେଟ୍‌କୁ ପ୍ରବେଶିତ କରେ, `AsyncLink<SlabPage>` ଅବଲମ୍ବନ କରେ:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: ଏକକ ସକେଟ୍ କିମ୍ବା କ୍ରମାନୁସାରେ ପର୍ଟ ପୁଲ୍।
- `bind_reuse_port`: ବହୁ-କୋର worker ଗୁଡ଼ିକ ପାଇଁ ସମାନ ପର୍ଟ ଭାଗବଣ୍ଡା, କର୍ନେଲ୍‌କୁ ଷ୍ଟ୍ରିମ୍ ଅନୁସାରେ ବିତରଣ କରିଦିଆଯାଏ।
- ସୃଷ୍ଟି ସମୟରେ GSO ଓ Linux `UDP_GRO` ଖୋଜାଯାଏ; `with_mtu` ବିଜ୍ଞାପିତ ପଥ MTUକୁ ଅତିକ୍ରମ କରେ।
- `set_ttl` IPv4 TTL କିମ୍ବା IPv6 ହପ୍-କୁଣ୍ଟ୍ ସେଟ୍ କରେ, `set_ecn` ଆଉଟ୍-ଗୋଇଂ ECN ମାର୍କର୍ ବଦଳାଏ।

`TcpLink` `[u16_be ଲମ୍ବ | ପେଲୋଡ୍]` ଫ୍ରେମିଂ ବିଶିଷ୍ଟ ବିଶ୍ୱସନୀୟ ସ୍ଟ୍ରିମ୍ ପ୍ରଦାନ କରେ, `LinkCaps::RELIABLE_STREAM` ଘୋଷଣା କରେ ଏବଂ 2-ବାଇଟ୍ ରିଜର୍ଭ୍ଡ ହେଡର ଏବଂ ଜିରୋ-କପି `BytesMut` ଅନୁକୂଳିତ ବଫର୍ ମାଧ୍ୟମରେ ଫ୍ରେମିଂ ପ୍ରେରଣ ଓ ଗ୍ରହଣକୁ ସମର୍ଥନ କରେ (`recv_frame_bytes_mut` ମଧ୍ୟ ପ୍ରଦାନ କରେ, ଯାହା ସିଧାସଳଖ ନିୟନ୍ତ୍ରିତ `BytesMut` ଫ୍ରେମ୍ କାଟି ବାହାର କରେ)। `connect` ଲିଙ୍କ୍ ସ୍ଥାପନ କରେ, `connect_reuse` ଓ `sim_open_reuse` TCP ସମକାଳୀନ ଓପନ୍କୁ ସମର୍ଥନ କରେ, `TcpListener::bind` ଓ `accept` ସଂଯୋଗ ଗ୍ରହଣ କରେ। `TcpError` ଓ `TcpResult` ତ୍ରୁଟିଗୁଡ଼ିକୁ ଏକତ୍ରିତ କରେ।

### `HioMpConn` ଓ `HioMpListener`

`HioMpConn` ଏକକ-ସେସନ୍ ସଂଯୋଗ ହ୍ୟାଣ୍ଡଲ୍, ତଳ-ସ୍ତର ରିଆକ୍ଟର୍ ବନ୍ଦ ପର୍ଯ୍ୟନ୍ତ ଚାଲୁଥାଏ:

- `connect(link_li, peer_addr_li, cfg)`: କ୍ଲାଇଏଣ୍ଟ ଡାଇଲ୍-ଅପ୍, ପଥ `(link, peer_addr)` ଯୁଗଳରେ ସ୍ଥାପିତ ହୁଏ।
- `listen(link_li, cfg)`: ସର୍ଭର ବାଣ୍ଡିତ ଲିଙ୍କ ଉପରେ ସେସନ୍ ସ୍ଥାପନ କରେ।
- `from_punched(role, path_li, cfg)`: ପanch କରି ମିଳିଥିବା `PunchedPath` ସିଧାସଳ୍କ ବ୍ୟବହାର କରେ, ସ୍ଥାନୀୟ ଓ ଦୂରବର୍ତ୍ତୀକୁ ଗୋଟିଏ-ଏକକ ଅନୁକୂଳ ରଖେ।
- `handle()`: କ୍ରସ୍-କୋର worker ର `&MpShardHandle` ପ୍ରାପ୍ତ କରେ।
- `local_addr_li()`: ତଳ-ସ୍ତର ଲିଙ୍କର ବାଣ୍ଡିତ ଆଦ୍ରେସ୍।
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: ଚାଲୁଥିବା ସେସନ୍‌କୁ ହଟ୍-ଅଡ୍ ପଥ।
- `path_delivered_li()` / `path_rx_byte_li()`: ପ୍ରତି-ପଥ ଅକ୍ଡ୍ / RX ବାଇଟ୍ ସଂକଳନ।
- `telemetry()`: ଅ-ଧାରୀ telemetry ପାଠନ ହ୍ୟାଣ୍ଡଲ୍।
- `into_handle()`: ହ୍ୟାଣ୍ଡଲ୍ ଖପାଏ, କ୍ରସ୍-ଥ୍ରେଡ୍ ସ୍ଥାନାନ୍ତର ପାଇଁ `MpShardHandle` ନେଇ ଯାଏ।

`HioMpListener::plan(addr, port_cnt, cfg)` କେବଳ ବାଣ୍ଡିଂ ଯୋଜନା ରେକର୍ଡ କରେ, `accept` ସମୟରେ hio ରଣ୍ଟାଇମ୍ ଭିତରେ ପର୍ଟ ବାଣ୍ଡ କରି ସର୍ଭର `HioMpConn<HioUdpLink>` ଫେରାଏ; `plan_addr_li` ନିର୍ଦ୍ଦିଷ୍ଟ ଆଦ୍ରେସ୍ ପୁନର୍ବ୍ୟବହାର କରିପାରେ।

### ସେଆର୍ଡ ସେସନ୍ ହ୍ୟାଣ୍ଡଲ୍ `MpSessionHandle`

`HioMpConn` ଓ `MuxSessionHandle` ଉଭୟ `Deref` ମାଧ୍ୟମରେ `MpSessionHandle` ପୁନର୍ବ୍ୟବହାର କରନ୍ତି, ଷ୍ଟ୍ରିମ୍, ଡାଟାଗ୍ରାମ, ହ୍ୟାଣ୍ଡଶେକ୍ ଓ ଗଣନା ପଦ୍ଧତି କେବଳ ଗୋଟିବାର ଅବଲମ୍ବନ କରେ:

- `open_stream` / `send` / `recv`: ବିଶ୍ୱସନୀୟ ଷ୍ଟ୍ରିମ୍।
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: ଅବିଶ୍ୱସନୀୟ ଡାଟାଗ୍ରାମ।
- `close`: ମୃଦୁ ବନ୍ଦ।
- `wait_established` / `is_established`: ହ୍ୟାଣ୍ଡଶେକ୍ ସମ୍ପୂର୍ଣ୍ଣତା ଅପେକ୍ଷା କିମ୍ବା ପ୍ରଶ୍ନ।
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: ଗଣନା ଓ ପଥ ସ୍ନାପ୍ସହୋଟ୍।
- `handle()`: `MpShardHandle` ପ୍ରାପ୍ତ କରେ।

### `MpShardHandle`

କ୍ରସ୍-କୋର କୋ-ର୍ୟୁଟିନ୍ ଓ ରିଆକ୍ଟର୍ ମଧ୍ୟରେ ସୀମାବଦ୍ଧ ହ୍ୟାଣ୍ଡଲ୍, `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, ଡାଟାଗ୍ରାମ ପ୍ରସ୍ତାର-ପ୍ରାପ୍ତ ଓ `close` ସମର୍ଥନ କରେ। ଏହା `Rc<RefCell<_>>` ସେସନ୍ ଅବସ୍ଥାକୁ ରିଆକ୍ଟର୍ ଥ୍ରେଡ୍ ଭିତରୁ ବାହାର କରି ଆଣିବାରୁ ରୋକେ।

### `HioMpMux` ଓ `MuxSessionHandle`

`HioMpMux` ଅଫସ୍କାରଡ୍ ସେସନ୍ ID ଅନୁସାରେ ସେଆର୍ଡ UDP ପର୍ଟ ଓ ଏକ TCP ଲିଷ୍ଟନ୍ ପର୍ଟ ପୁନର୍ବ୍ୟବହାର କରେ:

- `new(udp_li, tcp_listener_li)`: ଏକକ-ଥ୍ରେଡ୍ ମଲ୍ଟିପ୍ଲେକ୍ସର୍ ଆରମ୍ଭ କରେ।
- `register(key, cfg)`: `ObfsKey` ଦ୍ୱାରା ସେସନ୍ ଟିଆକରେଡ୍ କରେ, `MuxSessionHandle` ଫେରାଏ।
- `attach_udp_link` / `attach_tcp_link`: ରୋଭିଂ୍ କିମ୍ବା ଫଲବ୍ୟାକ୍ କାରିଅର୍କୁ ଅଧିଷ୍ଟିତ ସେସନ୍‌ରେ ଲଗାଏ।
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: ପ୍ରଶାସନିକ ପାର୍ଶ୍ୱ ପ୍ରଶ୍ନ।
- `send_punch`: ସେଆର୍ଡ UDP ସକେଟ୍‌ରୁ ଅଫସ୍କାରଡ୍ ପanch ପ୍ରୋବ୍ ପ୍ୟାକେଟ୍ ପଠାଏ।
- `dial_mux_tcp`: ପରାମ୍ପରୀକ ସେଆର୍ଡ TCP ଲିଷ୍ଟନ୍ ପର୍ଟରେ ଡାଇଲ୍-ଅପ୍ କରି ଅଧିକୃତି ସମ୍ପୂର୍ଣ୍ଣ କରେ।

`MuxSessionHandle` ହେଉଛି `HioMpMux` ଭିତରେ ଟିଆକରେଡ୍ ଏକକ-ସେସନ୍ ହ୍ୟାଣ୍ଡଲ୍:

- `session_id()`: ଟିଆକରେଡ୍ ସେସନ୍ ସଂଖ୍ୟା।
- `path_cnt()`: ମଲ୍ଟିପ୍ଲେକ୍ସର୍ ମାଧ୍ୟମରେ ନିଲେଖିତ ବର୍ତ୍ତମାନ ପଥ ସଂଖ୍ୟା।
- ଅନ୍ୟାନ୍ୟ ଷ୍ଟ୍ରିମ୍, ଡାଟାଗ୍ରାମ, ହ୍ୟାଣ୍ଡଶେକ୍ ଓ ଗଣନା ପଦ୍ଧତି `Deref` ମାଧ୍ୟମରେ `MpSessionHandle` ପୁନର୍ବ୍ୟବହାର କରେ।

`mux_driver_cfg`, `mux_runtime_builder` ଓ `tcp_rx_cap` ସର୍ଭର ପାଇଁ ପରାମର୍ଶିତ ସଂରଚନା ପ୍ରଦାନ କରେ।

### ପanch ହୋଷ୍ଟ

`HioPunchHost` [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) ର `PunchHost` ଅବଲମ୍ବନ କରେ, UDP ବାଣ୍ଡିଂ, ପର୍ଟ ପୁଲ୍, TCP ସମମୁହୂର୍ତ୍ତକ ଖୋଲିବା, ସୁପ୍ତି ଓ ଘଣ୍ଟି ପ୍ରଦାନ କରେ, ଯାହା ଫଳରେ ପanch ନିୟମ ଗୁଡ଼ିକ ପ୍ରକୃତ ସକେଟ୍ ଉପରେ ସିଧାସଳ୍କ ଚାଲିପାରେ।

`ObfsPunchHost::new(key, dir_client)` ଏହା ଉପରେ ଅଗ୍ର [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) ଯୋଡ଼େ, ଯାହା ସମସ୍ତ ପanch ନିୟମକୁ ଅଫସ୍କାରଡ୍ ଲିଙ୍କ ଉପରେ ସ୍ୱଚ୍ଛ ଭାବେ କାମ କରିବା ଦିଏ; `new_aead256` ଦିଗ-ନିର୍ଭର AES-256-GCM କି ନେଇ ବ୍ୟବହାର କରେ।

### ସମ୍ବନ୍ଧିତ crate

- [hio](https://atomgit.com/net3/hio): ତଳ-ସ୍ତର ଶେଷକରୀ ଅସିଙ୍କ୍ରୋନସ୍ ରଣ୍ଟାଇମ୍ ଓ ସକେଟ୍।
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): ବହୁପଥ ପ୍ରୋଟୋକଲ୍ ସ୍ଥିତ୍ୟାନ୍ତର କଳାପଟଂ।
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): ଲିଙ୍କ ଅଭିଜ୍ଞତା ଓ ବଫର trait।
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): ଅଫସ୍କାରଣ ଓ AEAD ପ୍ରବେଶିତ କରଣ।
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): ପanch ନିୟମ ଓ ସମନ୍ୱୟ।

## ପ୍ରଦର୍ଶନ ମୂଲ୍ୟାୟନ ବିବରଣୀ

${ ./bench/detail.md }
