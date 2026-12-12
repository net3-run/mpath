# hio ਦੇ ਆਧਾਰ 'ਤੇ ਮਲਟੀ-ਪਾਥ ਟ੍ਰਾਂਸਪੋਰਟ ਅਡੈਪਟੇਸ਼ਨ ਲੇਅਰ

`mpath-hio` sans-I/O ਦੇ [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) ਸੈਸ਼ਨ ਨੂੰ [hio](https://atomgit.com/net3/hio) ਰੰਨਟਾਈਮ ਤੱਕ ਜੋੜਦਾ ਹੈ।

ਇੱਕ reactor ਕਾਰਜ ਸੈਸ਼ਨ ਅਵਸਥਾ ਰੱਖਦਾ ਹੈ, ਕਈ ਭੇਜ/ਪ੍ਰਾਪਤ ਕਾਰਜ ਹੇਠਲੀ ਲਿੰਕ ਨੂੰ ਚਲਾਉਂਦੇ ਹਨ, ਅੰਤਰ-ਥ੍ਰੈਡ ਕਾਲਰ ਬਾਊਂਡਡ ਸ਼ਰਡ ਹੈਂਡਲ ਰਾਹੀਂ reactor ਨਾਲ ਸੰਚਾਰ ਕਰਦੇ ਹਨ। ਇਹ crate ਸਿਰਫ਼ ਅਡੈਪਟੇਸ਼ਨ ਕਰਦਾ ਹੈ: ਜ਼ੀਰੋ-ਕੋਪੀ ਪੇਜ ਪੂਲ, UDP/TCP ਕੈਰੀਅਰ, ਸਾਂਝੇ ਪੋਰਟ ਮਲਟੀਪਲੈਕਸਿੰਗ ਅਤੇ ਖੋਰਾਬ ਹੋਸਟ, hio ਦੇ ਰੰਨਟਾਈਮ ਅਤੇ ਸੈੱਡੂਲਿੰਗ ਦੁਹਰਾਏ ਨਹੀਂ ਲਾਉਂਦਾ।

## ਪ੍ਰਫਾਰਮੈਨਸ ਤੁਲਨਾ

${ ./bench/overview.md }

## ਵਰਤੋਂ ਅਤੇ ਇੰਟਰਫੇਸ

```rust
//! hio ਰੰਨਟਾਈਮ 'ਤੇ ਦੋ-ਲਿੰਕ UDP ਮਲਟੀ-ਪਾਥ ਸੈਸ਼ਨ ਸਥਾਪਤ ਕਰਨ ਅਤੇ ਇੱਕ ਸਟ੍ਰਿੰਸ ਭੇਜਣ ਦਾ ਡਿਮੋ।

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // ਸਰਵਰ ਪੋਰਟ 0 'ਤੇ ਦੋ UDP ਲਿੰਕ ਬਾਈਂਡ ਕਰਦਾ ਹੈ, accept ਤੋਂ ਬਾਅਦ ਹੀ ਅਸਲ ਵਿੱਚ ਪੋਰਟ ਜ਼ਹਿਰੇਂਦਾ ਹੈ
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // ਕਲਾਇੰਟ ਉਸੇ ਪਤਾ 'ਤੇ ਦੋ ਲਿੰਕ ਬਾਈਂਡ ਕਰਦਾ ਹੈ, ਅਤੇ ਸਰਵਰ ਦੇ ਅਸਲ ਪਤਿਆਂ ਨਾਲ ਸਮਮਿਤੀ ਦੋ ਰਾਹ ਬਣਾਉਂਦਾ ਹੈ
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // ਇੱਕ ਕ੍ਰਮਬੱਧ ਹਾਈ-ਸਪੀਡ ਸਟ੍ਰਿੰਸ ਖੋਲ੍ਹੋ, ਭੇਜਣ ਤੋਂ ਤੁਰੰਤ FIN ਸਮੇਤ ਲਿਖਣ ਦਿਸ਼ਾ ਬੰਦ ਕਰੋ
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
    println!("{} ਬਾਈਟ ਮਿਲੇ", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

ਪੂਰਾ ਕੋਡ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs) 'ਚ ਦੇਖੋ।

### `SlabPage` ਅਤੇ `LocalSlabPool`

`SlabPage` ਥ੍ਰੈਡ-ਲੋਕਲ ਏਰੇਨਾ ਤੋਂ ਮਿਲਦਾ ਇੱਕ ਮੁੜਵਰਤੋਂ ਯੋਗ ਪੇਜ ਹੈ, `SLAB_CAP` 2 KiB ਹੈ। ਇਹ `mpath_link::OwnedBuf` ਲੰਬਾਉਂਦਾ ਹੈ, ਅਤੇ ਹੀਡ ਕਰਸਰ ਨਾਲ ਰਿਜ਼ਰਵਡ ਖੇਤਰ ਦਰਜ ਕਰਦਾ ਹੈ:

- `clear` / `copy_from` / `try_copy_from`：ਉਸੇ ਮੈਮੋਰੀ ਬਲਾਕ ਵਿੱਚ ਮੁੜ-ਲਿਖਣਾ।
- `reserve_head` / `advance` / `unadvance`：ਲਿੰਕ 'ਤੇ in-place ਹੀਡ ਜੋੜਨਾ/ਹਟਾਉਣਾ, ਪੇਲੋਡ ਨਹੀਂ ਹਿਲਾਉਂਦਾ।
- `prepare_for_rx` / `prepare_len`：ਪ੍ਰਾਪਤ ਕਰਨ ਤੋਂ ਪਹਿਲਾਂ ਲੰਬਾਈ ਅਤੇ ਲਿਖਣ-ਯੋਗ ਰੇਂਜ ਤਿਆਰ ਕਰਨਾ।

`LocalSlabPool::new(prealloc)` ਪਹਿਲਾਂ ਤੋਂ allocate ਕੀਤਾ arena ਬਣਾਉਂਦਾ ਹੈ, `take` ਡਿਫਾਲਟ ਪੇਜ ਲੈਂਦਾ ਹੈ, `take_for(cap)` ਉਹ ਸਭ ਤੋਂ ਛੋਟਾ ਪੇਜ ਲੈਂਦਾ ਹੈ ਜੋ `cap` ਨੂੰ ਸਮਾ ਸਕੇ, `SlabPage` `Drop` ਹੋਣ ਸਾਰ ਤੁਰੰਤ ਪੂਲ ਵਿੱਚ ਵਾਪਸ ਹੋ ਜਾਂਦਾ ਹੈ, ਅਤੇ `trim_idle_rss` ਖਾਲੀ ਸਮੇਂ ਭੌਤਿਕ ਪੇਜ ਸਿਸਟਮ ਨੂੰ ਵਾਪਸ ਕਰਦਾ ਹੈ।

### UDP ਅਤੇ TCP ਕੈਰੀਅਰ

`HioUdpLink` ਇੱਕ ਟਿਊਨ-ਡ UDP socket ਨੂੰ ਵਰੈਪ ਕਰਦਾ ਹੈ, `AsyncLink<SlabPage>` ਲੰਬਾਉਂਦਾ ਹੈ:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`：ਇੱਕ socket ਜਾਂ ਕ੍ਰਮਬੱਧ ਪੋਰਟ ਪੂਲ।
- `bind_reuse_port`：ਮਲਟੀ-ਕੋਰ ਵਰਕਰਾਂ ਲਈ ਉਸੇ ਪੋਰਟ ਨੂੰ ਸਾਂਝਾ ਕਰਦਾ ਹੈ, ਕਰਨਲ ਸਟ੍ਰਿੰਸ ਅਨੁਸਾਰ ਭਾਗਤ ਕਰਦਾ ਹੈ।
- ਬਣਾਉਣ 'ਤੇ GSO ਅਤੇ Linux `UDP_GRO` ਦੀ ਖੋਜ ਕਰਦਾ ਹੈ; `with_mtu` ਘੋਸ਼ਿਤ ਕੀਤੇ ਪਾਥ MTU 'ਤੇ ਓਵਰਰਾਈਡ ਕਰਦਾ ਹੈ।
- `set_ttl` IPv4 TTL ਜਾਂ IPv6 ਹੌਪ ਕਾਊਂਟ ਸੈੱਟ ਕਰਦਾ ਹੈ, `set_ecn` ਆਉਟਗੋਇੰਗ ECN ਮਾਰਕਰ ਟੋਗਲ ਕਰਦਾ ਹੈ।

`TcpLink` `[u16_be ਲੰਬਾਈ | ਪੇਲੋਡ]` ਆਧਾਰਿਤ ਫਰੇਮਿੰਗ ਵਾਲਾ ਭਰੋਸੇਯੋਗ ਸਟ੍ਰੀਮ ਪ੍ਰਦਾਨ ਕਰਦਾ ਹੈ, `LinkCaps::RELIABLE_STREAM` ਦਾ ਐਲਾਨ ਕਰਦਾ ਹੈ ਅਤੇ 2-ਬਾਈਟ ਰਿਜ਼ਰਵ ਕੀਤੇ ਹੈੱਡਰ ਤੇ ਜ਼ੀਰੋ-ਕਾਪੀ `BytesMut` ਬਫ਼ਰ ਅਨੁਕੂਲਨ ਰਾਹੀਂ ਫਰੇਮਾਂ ਦੇ ਭੇਜਣ-ਪ੍ਰਾਪਤ ਕਰਨ ਦਾ ਸਮਰਥਨ ਦਿੰਦਾ ਹੈ (ਇਸ ਤੋਂ ਇਲਾਵਾ `recv_frame_bytes_mut` ਸਿੱਧਾ ਨਿਯੰਤਰਿਤ `BytesMut` ਫਰੇਮ ਕੱਢ ਕੇ ਦਿੰਦਾ ਹੈ)। `connect` ਕਨੈਕਸ਼ਨ ਬਣਾਉਂਦਾ ਹੈ, `connect_reuse` ਅਤੇ `sim_open_reuse` TCP ਨੂੰ ਇੱਕੋ ਸਮੇਂ ਖੋਲ੍ਹਣ ਦਾ ਸਮਰਥਨ ਦਿੰਦੇ ਹਨ, ਜਦਕਿ `TcpListener::bind` ਅਤੇ `accept` ਕਨੈਕਸ਼ਨਾਂ ਨੂੰ ਸਵੀਕਾਰ ਕਰਦੇ ਹਨ। `TcpError` ਅਤੇ `TcpResult` ਤਰੁੱਟੀਆਂ ਨੂੰ ਸੰਖੇਪ ਕਰਦੇ ਹਨ।

### `HioMpConn` ਅਤੇ `HioMpListener`

`HioMpConn` ਇੱਕ ਸੈਸ਼ਨ ਕਨਕਸ਼ਨ ਹੈਂਡਲ ਹੈ, ਹੇਠਲਾ reactor ਬੰਦ ਹੋਣ ਤੱਕ ਚਲਦਾ ਰਹਿੰਦਾ ਹੈ:

- `connect(link_li, peer_addr_li, cfg)`：ਕਲਾਇੰਟ ਡਾਇਲ ਕਰਦਾ ਹੈ, ਪਾਥ `(link, peer_addr)` ਜੋੜਿਆਂ 'ਚ ਬਣਦੇ ਹਨ।
- `listen(link_li, cfg)`：ਸਰਵਰ ਪਹਿਲਾਂ-ਤੋਂ ਬਾਈਂਡ ਕੀਤੇ ਲਿੰਕ 'ਤੇ ਸੈਸ਼ਨ ਬਣਾਉਂਦਾ ਹੈ।
- `from_punched(role, path_li, cfg)`：ਖੋਰਾਬ ਨਾਲ ਮਿਲੇ `PunchedPath` ਦਾ ਸਿੱਧਾ ਉਪਭੋਗ ਕਰਦਾ ਹੈ, ਲੋਕਲ ਅਤੇ ਰਿਮੋਟ ਇੱਕ-ਭਾਗ ਭਾਗ ਬਣਾਈ ਰੱਖਦਾ ਹੈ।
- `handle()`：ਅੰਤਰ-ਕੋਰ ਵਰਕਰ ਦਾ `&MpShardHandle` ਪ੍ਰਾਪਤ ਕਰੋ।
- `local_addr_li()`：ਹੇਠਲੇ ਲਿੰਕ ਦਾ ਬਾਈਂਡਡ ਪਤਾ।
- `path_adder()` / `add_punched_path` / `add_punched_path_li`：ਚੱਲਦੇ ਸੈਸ਼ਨ 'ਚ ਹਾਟ-ਏਡ ਪਾਥ।
- `path_delivered_li()` / `path_rx_byte_li()`：ਪਾਥ-ਦਰ-ਪਾਥ ਕੁੱਲ acked / RX ਬਾਈਟ।
- `telemetry()`：ਅ-ਧਾਰਕ telemetry ਪੜ੍ਹਨ ਹੈਂਡਲ।
- `into_handle()`：ਹੈਂਡਲ ਖਤਮ ਕਰਕੇ `MpShardHandle` ਲੈ ਲੈਂਦਾ ਹੈ, ਅੰਤਰ-ਥ੍ਰੈਡ ਘੁੰਮਾਉਣ ਲਈ।

`HioMpListener::plan(addr, port_cnt, cfg)` ਸਿਰਫ਼ ਬਾਈਂਡਿੰਗ ਯੋਜਨਾ ਦਰਜ ਕਰਦਾ ਹੈ, `accept` ਤੇ hio ਰੰਨਟਾਈਮ 'ਚ ਪੋਰਟ ਬਾਈਂਡ ਕਰਕੇ ਸਰਵਰ `HioMpConn<HioUdpLink>` ਮੋੜਦਾ ਹੈ; `plan_addr_li` ਨਿਰਦਿਸ਼ਟ ਪਤਾ ਦਾ ਮੁੜਵਰਤੋਂ ਕਰ ਸਕਦਾ ਹੈ।

### ਸਾਂਝਾ ਸੈਸ਼ਨ ਹੈਂਡਲ `MpSessionHandle`

`HioMpConn` ਅਤੇ `MuxSessionHandle` ਦੋਵੇਂ `Deref` ਰਾਹੀਂ `MpSessionHandle` ਦਾ ਮੁੜਵਰਤੋਂ ਕਰਦੇ ਹਨ, ਸਟ੍ਰਿੰਸ, ਡੇਟਾਗ੍ਰਾਮ, ਹੈਂਡਸ਼ੇਕ ਅਤੇ ਸਟੈਟਿਸਟਿਕਸ ਮੈਥਡ ਸਿਰਫ਼ ਇੱਕ ਵਾਰ ਲੰਬਾਉਂਦੇ ਹਨ:

- `open_stream` / `send` / `recv`：ਭਰੋਸੇਯੋਗ ਸਟ੍ਰਿੰਸ।
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`：ਅਭਰੋਸੇਯੋਗ ਡੇਟਾਗ੍ਰਾਮ।
- `close`：ਸੁਭਾਵਿਤ ਰੂਪ ਵਿੱਚ ਬੰਦ ਕਰਨਾ।
- `wait_established` / `is_established`：ਹੈਂਡਸ਼ੇਕ ਪੂਰਾ ਹੋਣਾ ਚਾਹੀਂਦਾ ਜਾਂ ਜਾਣਚੈਣ ਕਰੋ।
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`：ਸਟੈਟਿਸਟਿਕਸ ਅਤੇ ਪਾਥ ਸਨਾਪਸ਼ਾਟ।
- `handle()`：`MpShardHandle` ਪ੍ਰਾਪਤ ਕਰੋ।

### `MpShardHandle`

ਅੰਤਰ-ਕੋਰ ਕੋਰੋਟਾਈਨ ਅਤੇ reactor ਵਿਚਕਾਰ ਬਾਊਂਡਡ ਹੈਂਡਲ, `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, ਡੇਟਾਗ੍ਰਾਮ ਭੇਜਣ-ਪ੍ਰਾਪਤ ਕਰਨ ਅਤੇ `close` ਦਾ ਸਮਰਥਨ। ਇਹ `Rc<RefCell<_>>` ਸੈਸ਼ਨ ਅਵਸਥਾ ਨੂੰ reactor ਥ੍ਰੈਡ ਤੋਂ ਬਾਹਰ ਲੈ ਜਾਣ ਤੋਂ ਰੋਕਦਾ ਹੈ।

### `HioMpMux` ਅਤੇ `MuxSessionHandle`

`HioMpMux` ਓਬਫਸਕੇਟੇਡ ਸੈਸ਼ਨ ID ਅਨੁਸਾਰ ਸਾਂਝੇ UDP ਪੋਰਟ ਅਤੇ ਇੱਕ TCP ਲਿਸਨਿੰਗ ਪੋਰਟ ਦਾ ਮੁੜਵਰਤੋਂ ਕਰਦਾ ਹੈ:

- `new(udp_li, tcp_listener_li)`：ਇੱਕ-ਥ੍ਰੈਡ ਮਲਟੀਪਲੈਕਸਰ ਚਾਲੂ ਕਰੋ।
- `register(key, cfg)`：`ObfsKey` ਨਾਲ ਸੈਸ਼ਨ ਦਰਜ ਕਰੋ, `MuxSessionHandle` ਮੋੜਾਉਂਦਾ ਹੈ।
- `attach_udp_link` / `attach_tcp_link`：ਰੋਮਿੰਗ ਜਾਂ ਫਾਲਬੇਕ ਕੈਰੀਅਰ ਨੂੰ ਮੌਜੂਦਾ ਸੈਸ਼ਨ ਨਾਲ ਜੋੜੋ।
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`：ਮੇਨੇਜ਼ਮੈਂਟ-ਪਲੇਨ ਕੁਆਰੀ।
- `send_punch`：ਸਾਂਝੇ UDP socket ਤੋਂ ਓਬਫਸਕੇਟ ਕੀਤਾ ਖੋਰਾਬ ਪ੍ਰੋਬ ਪੇਕਟ ਭੇਜੋ।
- `dial_mux_tcp`：ਸਾਮ੍ਹਣੇ ਵਾਲੇ ਸਾਂਝੇ TCP ਲਿਸਨਿੰਗ ਪੋਰਟ 'ਤੇ ਡਾਇਲ ਕਰਕੇ ਓਥੈਂਟਿਕੇਸ਼ਨ ਪੂਰਾ ਕਰੋ।

`MuxSessionHandle` `HioMpMux` 'ਚ ਦਰਜ ਕੀਤੇ ਇੱਕ ਸੈਸ਼ਨ ਦਾ ਹੈਂਡਲ ਹੈ:

- `session_id()`：ਦਰਜ ਸੈਸ਼ਨ ਨੰਬਰ।
- `path_cnt()`：ਮਲਟੀਪਲੈਕਸਰ ਰਾਹੀਂ ਦਰਜ ਕੀਤੇ ਮੌਜੂਦਾ ਪਾਥ ਗਿਣਤੀ।
- ਬਾਕੀ ਸਟ੍ਰਿੰਸ, ਡੇਟਾਗ੍ਰਾਮ, ਹੈਂਡਸ਼ੇਕ ਅਤੇ ਸਟੈਟਿਸਟਿਕਸ ਮੈਥਡ `Deref` ਰਾਹੀਂ `MpSessionHandle` ਦਾ ਮੁੜਵਰਤੋਂ ਕਰਦੇ ਹਨ।

`mux_driver_cfg`, `mux_runtime_builder` ਅਤੇ `tcp_rx_cap` ਸਰਵਰ ਲਈ ਸਿਫ਼ਾਰਸ਼ ਕੀਤਾ ਕਨਫਿਗਰੇਸ਼ਨ ਪ੍ਰਦਾਨ ਕਰਦੇ ਹਨ।

### ਖੋਰਾਬ ਹੋਸਟ

`HioPunchHost` [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) ਦਾ `PunchHost` ਲੰਬਾਉਂਦਾ ਹੈ, UDP ਬਾਈਂਡਿੰਗ, ਪੋਰਟ ਪੂਲ, TCP ਸਮੋਮਟੇਨੀਅਸ ਓਪਨ, ਸਲੀਪ ਅਤੇ ਕਲਾਕ ਪ੍ਰਦਾਨ ਕਰਦਾ ਹੈ, ਤਾਂ ਜੋ ਖੋਰਾਬ ਸਟਰੈਟਜੀ ਸਿੱਧੇ ਅਸਲ socket 'ਤੇ ਚਲ ਸਕੇ।

`ObfsPunchHost::new(key, dir_client)` ਇਸ ਉੱਤੇ ਇੱਕ ਹੋਰ ਪਰਤ [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) ਵਰੈਪ ਕਰਦਾ ਹੈ, ਤਾਂ ਜੋ ਸਾਰੇ ਖੋਰਾਬ ਸਟਰੈਟਜੀ ਓਬਫਸਕੇਟ ਕੀਤੇ ਲਿੰਕ 'ਤੇ ਪਾਰਦਰਸ਼ੀ ਕੰਮ ਕਰ ਸਕਣ; `new_aead256` ਦਿਸ਼ਾ-ਪ੍ਰਤੀਕਿਰਿਆਤਮਕ AES-256-GCM ਕੁੰਜੀ ਵਰਤਦਾ ਹੈ।

### ਸੰਬੰਧਿਤ crate

- [hio](https://atomgit.com/net3/hio)：ਹੇਠਲਾ ਕੰਪਲੀਸ਼ਨ-ਆਊਟ ਅਸਿੰਕ੍ਰੋਨਿਕਸ ਰੰਨਟਾਈਮ ਅਤੇ socket।
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：ਮਲਟੀ-ਪਾਥ ਪ੍ਰੋਟੋਕੋਲ ਸਟੇਟ ਮਸ਼ੀਨ।
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：ਲਿੰਕ ਐਬਸਟ੍ਰੈਕਸ਼ਨ ਅਤੇ ਬਫ਼ਰ trait।
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)：ਓਬਫਸਕੇਸ਼ਨ ਅਤੇ AEAD ਵਰੈਪਿੰਗ।
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：ਖੋਰਾਬ ਸਟਰੈਟਜੀ ਅਤੇ ਕੋਆਰਡੀਨੇਸ਼ਨ।

## ਪ੍ਰਫਾਰਮੈਨਸ ਮੁਲਾਂਕਣ ਵਿਸਥਾਰ

${ ./bench/detail.md }
