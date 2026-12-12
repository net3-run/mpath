# hio ಆಧಾರಿತ ಮಲ್ಟಿ-ಪಾಸ್ ಟ್ರಾನ್ಸ್‌ಮಿಷನ್ ಅಡಾಪ್ಟೇಶನ್ ಪದರ

`mpath-hio` ಸ್ಯಾನ್ಸ್-I/O [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) ಸೆಷನ್‌ಗಳನ್ನು [hio](https://atomgit.com/net3/hio) ರನ್‌ಟೈಮ್‌ಗೆ ಸಂಪರ್ಕಿಸುತ್ತದೆ.

ಒಂದು ರೀ್ಯಾಕ್ಟರ್ ಟಾಸ್ಕ್ ಸೆಷನ್ ಸ್ಥಿತಿಯನ್ನು ಹಿಡಿದಿರುತ್ತದೆ, ಅನೇಕ ಸ್ವಿಪ್/ಮುದ್ರಣ ಟಾಸ್ಕ್‌ಗಳು ನಿಯೆರ್-ಲೆವೆಲ್ ಲಿಂಕ್‌ಗಳನ್ನು ಪ್ರೇರೇಪಿಸುತ್ತವೆ, ಕ್ರಾಸ್-ಥ್ರೆಡ್ ಕಾಲ್ ಮಾಡುವವರು ಬೌಂಡೆಡ್ ಶಾರ್ಡ್ ಹ್ಯಾಂಡಲ್‌ಗಳ ಮೂಲಕ ರೀ್ಯಾಕ್ಟರ್ ಜೊತೆ ಸಂವಾದಿಸುತ್ತಾರೆ. ಈ crate ಅಡಾಪ್ಟೇಶನ್ ಮಾತ್ರ ಮಾಡುತ್ತದೆ: ಜೀರೋ-ಕಾಪಿ ಪೇಜ್ ಪೂಲ್, UDP/TCP ಕ್ಯಾರಿಯರ್, ಷೇರ್ಡ್ ಪೋರ್ಟ್ ಮಲ್ಟಿಪ್ಲೆಕ್ಸಿಂಗ್ ಮತ್ತು ಪಚ್ ಹೋಸ್ಟ್, hio ನ ರನ್‌ಟೈಮ್ ಮತ್ತು ಸ್ಕೆಜುಲಿಂಗ್ ಅನ್ನು ಮತ್ತೆ ಅಳವಡಿಸುವುದಿಲ್ಲ.

## ಪ್ರದರ್ಶನ ಹೋಲಿಕೆ

${ ./bench/overview.md }

## ಬಳಕೆ ಮತ್ತು ಇಂಟರ್‌ಫೇಸ್

```rust
//! hio ರನ್‌ಟೈಮ್ ಮೇಲೆ ದ್ವಿ-ಲಿಂಕ್ UDP ಮಲ್ಟಿ-ಪಾಸ್ ಸೆಷನ್ ಸ್ಥಾಪಿಸಿ ಒಂದು ಸ್ಟ್ರೀಂ ತಲುಪಿಸುವ ಡೆಮೋ.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // ಸರ್ವರ್ ಪೋರ್ಟ್ 0 ನಲ್ಲಿ ಎರಡು UDP ಲಿಂಕ್‌ಗಳನ್ನು ಬೈಂಡ್ ಮಾಡುತ್ತದೆ, accept ನಂತರ ಪೋರ್ಟ್‌ ನಿಜವಾಗಿಯೂ ಸೀಟುಗೊಳ್ಳುತ್ತದೆ
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // ಕ್ಲೈಂಟ್ ಒಂದೇ ವಿಳಾಸದ ಎರಡು ಲಿಂಕ್‌ಗಳನ್ನು ಬೈಂಡ್ ಮಾಡಿ, ಸರ್ವರ್‌ನ ನಿಜವಾದ ವಿಳಾಸದಿಂದ ಸಮ್ಮಿತೀಯ ಎರಡು ಪಾಸ್‌ಗಳನ್ನು ಸ್ಥಾಪಿಸುತ್ತದೆ
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // ಒಂದು ಕ್ರಮಬದ್ಧ ಹೆಚ್ಚು-ವೇಗದ ಸ್ಟ್ರೀಂ ತೆರೆದು, ಮುದ್ರಿಸಿದ ತಕ್ಷಣ FIN ಸಹಿತ ಲೇಖನ ದಿಕ್ಕು ಮುಚ್ಚುತ್ತದೆ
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
    println!("{} ಬೈಟ್ ಸ್ವೀಕರಿಸಲಾಗಿದೆ", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

ಸಂಪೂರ್ಣ ಕೋಡ್ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs) ನಲ್ಲಿ ಲಭ್ಯ.

### `SlabPage` ಮತ್ತು `LocalSlabPool`

`SlabPage` ಥ್ರೆಡ್-ಅಡಿ ಆರ್‌ನ ಮೂಲಕ ಪುನರ್ಬಳಕೆ ಮಾಡಬಹುದಾದ ಪೇಜ್, `SLAB_CAP` 2 KiB. ಇದು `mpath_link::OwnedBuf` ಅನ್ನು ಅಳವಡಿಸಿಕೊಂಡು, ಮುಖ್ಯ ಭಾಗದ ಕರ್ಸರ್‌ನಲ್ಲಿ ಮುಂಗಡ ಸ್ಥಳವನ್ನು ದಾಖಲಿಸುತ್ತದೆ:

- `clear` / `copy_from` / `try_copy_from`: ಅದೇ ನೆನಪ್ಪತ್ರಿಕೆಯನ್ನು ಪುನಃಬಳಕೆ ಮಾಡಿಕೊಂಡು ಸಫ್ಟ್‌ವೇರಿಯನ್ನು ಪುನಃಲೇಖನ ಮಾಡುವುದು.
- `reserve_head` / `advance` / `unadvance`: ಲಿಂಕ್ ಮೇಲೆ ಅಸ್ಥಾನದಲ್ಲಿ ಮುಖ್ಯ ಭಾಗ ಸೇರಿಸು/ಹೋಗಿಸು, ಲೋಡ್‌ನು ಸರಿಸುವುದಿಲ್ಲ.
- `prepare_for_rx` / `prepare_len`: ಸ್ವೀಕರಿಸುವ ಮೊದಲು ಉದ್ದ ಮತ್ತು ಬರೆಯಬಹುದಾದ ಅಂತರವನ್ನು ಸಜ್ಜುಗೊಳಿಸುವುದು.

`LocalSlabPool::new(prealloc)` ಅಲೆವಾತರಿಸಿದ arena, `take` ಪೂರ್ವನಿಯೋಜಿತ ಪುಟವನ್ನು ತೆಗೆದುಕೊಳ್ಳುತ್ತದೆ, `take_for(cap)` `cap` ತುಂಬಿಸಬಲ್ಲ ಅತ್ಯಂತ ಚಿಕ್ಕ ಪುಟವನ್ನು ತೆಗೆದುಕೊಳ್ಳುತ್ತದೆ, `SlabPage` `Drop` ಆದ ತಕ್ಷಣ ಪೂಲಿಗೆ ಮರಳಿಸಲಾಗುತ್ತದೆ, `trim_idle_rss` ನಿಷ್ಕ್ರಿಯ ಸಮಯದಲ್ಲಿ ಭೌತಿಕ ಪುಟಗಳನ್ನು ವ್ಯವಸ್ಥೆಗೆ ಮರಳಿಸುತ್ತದೆ.

### UDP ಮತ್ತು TCP ಕ್ಯಾರಿಯರ್

`HioUdpLink` ಒಂದು ಸರಿಹೊಂದಿಸಿದ UDP ಸಾಕೆಟ್‌ನ್ನು ವಿನ್ಯಾಸ ಮಾಡುತ್ತದೆ, `AsyncLink<SlabPage>` ಅನ್ನು ಅಳವಡಿಸಿಕೊಳ್ಳುತ್ತದೆ:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: ಏಕ ಸಾಕೆಟ್ ಅಥವಾ ಕ್ರಮಿಕ ಪೋರ್ಟ್ ಪೂಲ್.
- `bind_reuse_port`: ಬಹು-ಕೋರ್ ವರ್ಕರ್‌ಗಳಿಗೆ ಒಂದೇ ಪೋರ್ಟ್ ಅನ್ನು ಷೇರ್ ಮಾಡಿ, ಕರ್ನೆಲ್‌ಗೆ ಸ್ಟ್ರೀಂ ಪ್ರಕಾರ ಹಂಚಿಕೆಗೆ ಬಿಡಿಸಲಾಗುತ್ತದೆ.
- ನಿರ್ಮಾಣ ಕಾಲದಲ್ಲಿ GSO ಮತ್ತು Linux `UDP_GRO` ಅನ್ವೇಷಿಸಲಾಗುತ್ತದೆ; `with_mtu` ಸೂಚಿಸಿದ ಪಾಸ್ MTU ಅನ್ನು ಮುಚ್ಚಿಹಾಕುತ್ತದೆ.
- `set_ttl` IPv4 TTL ಅಥವಾ IPv6 ಟ್ಟೆಪ್‌ಸೈಟ್‌ನನ್ನು ಹೊಂದಿಸುತ್ತದೆ, `set_ecn` ಹೊರಗಿನ ECN ಅಚ್ಚು ಸ್ವಿಚ್ ಮಾಡುತ್ತದೆ.

`TcpLink` `[u16_be ಉದ್ದ | ಪೇಲೋಡ್]` ಫ್ರೇಮಿಂಗ್ ಹೊಂದಿರುವ ವಿಶ್ವಸನೀಯ ಸ್ಟ್ರೀಮ್‌ನನ್ನು ಒದಗಿಸುತ್ತದೆ, `LinkCaps::RELIABLE_STREAM` ಘೋಷಿಸಿದೆ ಮತ್ತು 2-ಬೈಟ್ ರಿಸರ್ವ್ಡ್ ಹೆಡರ್ ಹಾಗೂ zero-copy `BytesMut` ಅನುಕೂಲಿಸಿದ ಬಫರ್ ಮೂಲಕ ಫ್ರೇಮ್ ಸಂವಹನಕ್ಕೆ ಬೆಂಬಲ ನೀಡುತ್ತದೆ (ಹೆಚ್ಚುವರಿಯಾಗಿ `recv_frame_bytes_mut` ನೇರವಾಗಿ ನಿಯಂತ್ರಿತ `BytesMut` ಫ್ರೇಮ್‌ನನ್ನು ಕತ್ತರಿಸಿಕೊಡುತ್ತದೆ). `connect` ಲಿಂಕ್ ಸ್ಥಾಪಿಸುತ್ತದೆ, `connect_reuse` ಮತ್ತು `sim_open_reuse` TCP ಸಮಾನಕಾಲಿಕ ಓಪನ್‌ಗೆ ಬೆಂಬಲ ನೀಡುತ್ತವೆ, `TcpListener::bind` ಮತ್ತು `accept` ಸಂಪರ್ಕಗಳನ್ನು ಸ್ವೀಕರಿಸುತ್ತವೆ. `TcpError` ಮತ್ತು `TcpResult` ದೋಷಗಳನ್ನು ಸಂಕಲನಗೊಳಿಸುತ್ತವೆ.

### `HioMpConn` ಮತ್ತು `HioMpListener`

`HioMpConn` ಏಕ-ಸೆಷನ್ ಸಂಪರ್ಕ ಹ್ಯಾಂಡಲ್, ನಿಯೆರ್-ಲೆವೆಲ್ ರೀ್ಯಾಕ್ಟರ್ ಮುಚ್ಚುವವರೆಗೂ ನಡೆಯುತ್ತಾ ಇರುತ್ತದೆ:

- `connect(link_li, peer_addr_li, cfg)`: ಕ್ಲೈಂಟ್ ಡಯಲ್ ಮಾಡುತ್ತದೆ, ಪಾಸ್‌ಗಳು `(link, peer_addr)` ಜೋಡಿಯಾಗಿ ಸ್ಥಾಪಿಸಲ್ಪಡುತ್ತವೆ.
- `listen(link_li, cfg)`: ಸರ್ವರ್ ಬೈಂಡ್ ಆದ ಲಿಂಕ್ ಮೇಲೆ ಸೆಷನ್ ಸ್ಥಾಪಿಸುತ್ತದೆ.
- `from_punched(role, path_li, cfg)`: ಪಚ್ ಮೂಲಕ ಪಡೆದ `PunchedPath` ಅನ್ನು ನೇರವಾಗಿ ಬಳಸುತ್ತದೆ, ಸ್ಥಳೀಯ ಮತ್ತು ದೂರದ ತೀರ ಒಂದೊಂದಕ್ಕೆ ತಾಳೆ ಮಾಡಿಕೊಳ್ಳುತ್ತದೆ.
- `handle()`: ಕ್ರಾಸ್-ಕೋರ್ ವರ್ಕರ್‌ನ `&MpShardHandle` ಪಡೆಯುತ್ತದೆ.
- `local_addr_li()`: ನಿಯೆರ್-ಲೆವೆಲ್ ಲಿಂಕ್ ಬೈಂಡ್ ವಿಳಾಸ.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: ನಡೆಯುತ್ತಿರುವ ಸೆಷನ್‌ಗೆ ಒಂದೇಬಾರಿಗೆ ಪಾಸ್‌ಗಳನ್ನು ಸೇರಿಸುವುದು.
- `path_delivered_li()` / `path_rx_byte_li()`: ಪ್ರತಿ ಪಾಸ್‌ನು ಸಂಕಲನ acked / RX ಬೈಟ್‌ಗಳು.
- `telemetry()`: ಹೊರಹಾಕದ ಟೆಲಿಮೆಟ್ರಿ ಓದು ಹ್ಯಾಂಡಲ್.
- `into_handle()`: ಹ್ಯಾಂಡಲ್‌ನನ್ನು ಬಳಸಿಕೊಂಡು `MpShardHandle` ಅನ್ನು ತೆಗೆದುಕೊಂಡು ಕ್ರಾಸ್-ಥ್ರೆಡ್ ವ್ಯವಹರಿಸಲು ಮಾಡುವುದು.

`HioMpListener::plan(addr, port_cnt, cfg)` ಬೈಂಡ್ ಯೋಜನೆಯನ್ನು ಮಾತ್ರ ದಾಖಲಿಸುತ್ತದೆ, `accept` ಕಾಲದಲ್ಲಿ hio ರನ್‌ಟೈಮ್‌ನಲ್ಲಿ ಪೋರ್ಟ್ ಬೈಂಡ್ ಮಾಡಿ ಸರ್ವರ್ `HioMpConn<HioUdpLink>` ಮರಳಿಸುತ್ತದೆ; `plan_addr_li` ನಿರ್ದಿಷ್ಟ ವಿಳಾಸವನ್ನು ಪುನರ್ಬಳಕೆ ಮಾಡಿಕೊಳ್ಳಬಹುದು.

### ಷೇರ್ಡ್ ಸೆಷನ್ ಹ್ಯಾಂಡಲ್ `MpSessionHandle`

`HioMpConn` ಮತ್ತು `MuxSessionHandle` ಎರಡೂ `Deref` ಮೂಲಕ `MpSessionHandle` ಅನ್ನು ಪುನರ್ಬಳಕೆ ಮಾಡಿಕೊಳ್ಳುತ್ತವೆ, ಸ್ಟ್ರೀಂ, ಡೇಟಾಗ್ರಾಮ್, ಹ್ಯಾಂಡ್‌ಶೇಕ್ ಮತ್ತು ಸಂಖ್ಯಾ ಪೂರ್ಣಾঙ্গಗಳು ಒಂದು ಬಾರಿ ಮಾತ್ರ ಅಳವಡಿಸಲ್ಪಡುತ್ತವೆ:

- `open_stream` / `send` / `recv`: ವಿಶ್ವಸನೀಯ ಸ್ಟ್ರೀಂ.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: ಅನಿಶ್ಚಿತ ಡೇಟಾಗ್ರಾಮ್.
- `close`: ಮೆಲ್ಲಗೆ ಮುಚ್ಚುವುದು.
- `wait_established` / `is_established`: ಹ್ಯಾಂಡ್‌ಶೇಕ್ ಪೂರ್ಣತೆಯನ್ನು ಕಾಯಲಿ ಅಥವಾ ಪಶ್ಚಿಸಿ.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: ಸಂಖ್ಯೆಗಳು ಮತ್ತು ಪಾಸ್ ಸ್ನಾಪ್‌ಶಾಟ್.
- `handle()`: `MpShardHandle` ಪಡೆಯುತ್ತದೆ.

### `MpShardHandle`

ಕ್ರಾಸ್-ಕೋರ್ ಕೋರೋಟಿನ್ ಮತ್ತು ರೀ್ಯಾಕ್ಟರ್ ನಡುವೆ ಬೌಂಡೆಡ್ ಹ್ಯಾಂಡಲ್, `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, ಡೇಟಾಗ್ರಾಮ್ ಸ್ವಿಪ್/ಮುದ್ರಣ ಮತ್ತು `close` ಅನ್ನು ಬೆಂಬಲಿಸುತ್ತದೆ. ಇದು `Rc<RefCell<_>>` ಸೆಷನ್ ಸ್ಥಿತಿಯನ್ನು ರೀ್ಯಾಕ್ಟರ್ ಥ್ರೆಡ್‌ಗೆ ಹೊರಗಿರಿಸುವುದನ್ನು ತಡೆಯುತ್ತದೆ.

### `HioMpMux` ಮತ್ತು `MuxSessionHandle`

`HioMpMux` ಅಭಿಸಂಕಟ ಸೆಷನ್ ID ಪ್ರಕಾರ ಷೇರ್ಡ್ UDP ಪೋರ್ಟ್ ಮತ್ತು ಒಂದು TCP ಲಿಸ್ಟನ್ ಪೋರ್ಟ್ ಅನ್ನು ಪುನರ್ಬಳಕೆ ಮಾಡಿಕೊಳ್ಳುತ್ತದೆ:

- `new(udp_li, tcp_listener_li)`: ಏಕ-ಥ್ರೆಡ್ ಮಲ್ಟಿಪ್ಲೆಕ್ಸರ್ ಆರಂಭಿಸುತ್ತದೆ.
- `register(key, cfg)`: `ObfsKey` ಮೂಲಕ ಸೆಷನ್ ನೋಂದಾಯಿಸಿ, `MuxSessionHandle` ಮರಳಿಸುತ್ತದೆ.
- `attach_udp_link` / `attach_tcp_link`: ರೋಮಿಂಗ್ ಅಥವಾ ಫಾಲ್‌ಬ್ಯಾಕ್ ಕ್ಯಾರಿಯರ್ ಅನ್ನು ಇರುವ ಸೆಷನ್‌ಗೆ ಹಾಚುಹಾಕುತ್ತದೆ.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: ನಿರ್ವಹಣೆ ಮುಖ್ಯ ಸಂಗ್ರಹಣೆ.
- `send_punch`: ಷೇರ್ಡ್ UDP ಸಾಕೆಟ್ ಮೂಲಕ ಅಭಿಸಂಕಟ ಪಚ್ ಪ್ರೊಬ್‌ಅಪ್ ಪ್ಯಾಕೆಟ್ ಕಳುಹಿಸುತ್ತದೆ.
- `dial_mux_tcp`: ಅಮುಖದ ಷೇರ್ಡ್ TCP ಲಿಸ್ಟನ್ ಪೋರ್ಟ್‌ಗೆ ಡಯಲ್ ಮಾಡಿ ಆಧಿಕೃತಿಕರಣ ಪೂರ್ಣಗೊಳಿಸುತ್ತದೆ.

`MuxSessionHandle` `HioMpMux` ಒಳಗಿನ ನೋಂದಾಯಿತ ಏಕ-ಸೆಷನ್ ಹ್ಯಾಂಡಲ್:

- `session_id()`: ನೋಂದಾಯಿತ ಸೆಷನ್ ಸಂಖ್ಯೆ.
- `path_cnt()`: ಮಲ್ಟಿಪ್ಲೆಕ್ಸರ್ ಮೂಲಕ ದಾಖಲಿಸಿದ ಪ್ರಸ್ತುತ ಪಾಸ್ ಸಂಖ್ಯೆ.
- ಉಳಿದ ಸ್ಟ್ರೀಂ, ಡೇಟಾಗ್ರಾಮ್, ಹ್ಯಾಂಡ್‌ಶೇಕ್ ಮತ್ತು ಸಂಖ್ಯಾ ಪೂರ್ಣಾಂಗಗಳು `Deref` ಮೂಲಕ `MpSessionHandle` ಅನ್ನು ಪುನರ್ಬಳಕೆ ಮಾಡಿಕೊಳ್ಳುತ್ತವೆ.

`mux_driver_cfg`, `mux_runtime_builder` ಮತ್ತು `tcp_rx_cap` ಸರ್ವರ್‌ಗೆ ಶಿಫಾರಸು ಮಾಡಿದ ವಿನ್ಯಾಸಗಳನ್ನು ನೀಡುತ್ತವೆ.

### ಪಚ್ ಹೋಸ್ಟ್

`HioPunchHost` [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) ನ `PunchHost` ಅನ್ನು ಅಳವಡಿಸಿಕೊಳ್ಳಿ, UDP ಬೈಂಡಿಂಗ್, ಪೋರ್ಟ್ ಪೂಲ್, TCP ಒಟ್ಟು ಆಫನ್, ಸ್ವಪ್ನ ಮತ್ತು ಗಡಿಯಾರವನ್ನು ನೀಡುತ್ತದೆ, ಪಚ್ ತಂತ್ರಗಳನ್ನು ನಿಜವಾದ ಸಾಕೆಟ್ ಮೇಲೆ ನೇರವಾಗಿ ಚಾಲನೆ ಮಾಡಬಹುದು.

`ObfsPunchHost::new(key, dir_client)` ಅದರ ಮೇಲೆ [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) ಪದರವನ್ನು ಮತ್ತೆ ಲೇಪಿಸುತ್ತದೆ, ಎಲ್ಲ ಪಚ್ ತಂತ್ರಗಳು ಅಭಿಸಂಕಟ ಲಿಂಕ್ ಮೇಲೆ ಪಾರದರ್ಶಕವಾಗಿ ಕಾರ್ಯನಿರ್ವಹಿಸುವಂತೆ ಮಾಡುತ್ತದೆ; `new_aead256` ದಿಕ್ಕು ಆಧಾರಿತ AES-256-GCM ಕೀ ಅನ್ನು ಬಳಸುತ್ತದೆ.

### ಸಂಬಂಧಿತ crate

- [hio](https://atomgit.com/net3/hio): ನಿಯೆರ್-ಲೆವೆಲ್ ಪೂರ್ಣ-ಆಸಿಂಕ್ರನಸ್ ರನ್‌ಟೈಮ್ ಮತ್ತು ಸಾಕೆಟ್.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): ಮಲ್ಟಿ-ಪಾಸ್ ಪ್ರೋಟೋಕಾಲ್ ಸ್ಥಿತಿ ಯಂತ್ರ.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): ಲಿಂಕ್ ಅಭಿಸಾಮಾನೀಕರಣ ಮತ್ತು ಬಫರ್ ಟ್ರೇಟ್.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): ಅಭಿಸಂಕಟ ಮತ್ತು AEAD ವಿನ್ಯಾಸ.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): ಪಚ್ ತಂತ್ರ ಮತ್ತು ಸಮನ್ವಯ.

## ಪ್ರದರ್ಶನ ಮೌಲ್ಯಮಾಪನ ವಿವರಗಳು

${ ./bench/detail.md }
