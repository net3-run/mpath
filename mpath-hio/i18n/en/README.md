# hio-Based Multipath Transport Adaptation Layer

`mpath-hio` wires the sans-I/O [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) session onto the [hio](https://atomgit.com/net3/hio) runtime.

A single reactor task owns session state; several I/O tasks drive the underlying links; cross-thread callers communicate with the reactor through a bounded sharded handle. This crate is purely an adapter: zero-copy page pool, UDP/TCP carriers, shared-port multiplexing, and a punching host — it does not re-implement hio's runtime or scheduler.

## Performance Comparison

${ ./bench/overview.md }

## Usage and API

```rust
//! Demonstrates establishing a dual-link UDP multipath session on the hio runtime and transferring one stream.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // The server binds two UDP links on port 0; the port is actually claimed only after accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // The client binds two links to the same address and establishes two symmetric paths using the server's actual addresses
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Opens an ordered high-speed stream; immediately after sending, the write direction is closed with a FIN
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
    println!("received {} bytes", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Full source: [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` and `LocalSlabPool`

`SlabPage` is a reusable page from a thread-local arena; `SLAB_CAP` is 2 KiB. It implements `mpath_link::OwnedBuf` and uses a head cursor to record reserved space:

- `clear` / `copy_from` / `try_copy_from`: overwrite contents in the same memory region.
- `reserve_head` / `advance` / `unadvance`: add or strip the head in place on the link without moving the payload.
- `prepare_for_rx` / `prepare_len`: normalize length and writable range before receiving.

`LocalSlabPool::new(prealloc)` preallocates the arena, `take` gets the default page, `take_for(cap)` gets the smallest page that can hold `cap`, `SlabPage` is immediately returned to the pool on `Drop`, and `trim_idle_rss` returns physical pages to the system when idle.

### UDP and TCP Carriers

`HioUdpLink` wraps a tuned UDP socket and implements `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: a single socket or a sequential port pool.
- `bind_reuse_port`: share a single port across multi-core workers; the kernel dispatches per flow.
- Probes GSO and Linux `UDP_GRO` at construction; `with_mtu` overrides the advertised path MTU.
- `set_ttl` sets IPv4 TTL or IPv6 hop limit; `set_ecn` toggles the outbound ECN mark.

`TcpLink` provides a reliable stream with `[u16_be length | payload]` framing, declares `LinkCaps::RELIABLE_STREAM`, and supports framed I/O via a 2-byte reserved header and zero-copy `BytesMut` adaptive buffering (also provides `recv_frame_bytes_mut` to directly slice out a controllable `BytesMut` frame). `connect` establishes a link, `connect_reuse` and `sim_open_reuse` support TCP simultaneous open, and `TcpListener::bind` with `accept` handle incoming connections. `TcpError` and `TcpResult` aggregate errors.

### `HioMpConn` and `HioMpListener`

`HioMpConn` is a single-session connection handle; the underlying reactor keeps running until it is closed:

- `connect(link_li, peer_addr_li, cfg)`: client-side dial; paths are established as `(link, peer_addr)` pairs.
- `listen(link_li, cfg)`: server-side session on already-bound links.
- `from_punched(role, path_li, cfg)`: uses `PunchedPath` directly from a hole-punching result, keeping local and remote endpoints in one-to-one correspondence.
- `handle()`: Obtain a `&MpShardHandle` from the cross-core worker.
- `local_addr_li()`: Underlying link-bound address.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: Hot-add paths to a running session.
- `path_delivered_li()` / `path_rx_byte_li()`: Per-path cumulative acked / RX bytes.
- `telemetry()`: A non-owning telemetry read handle.
- `into_handle()`: Consume the handle and take the `MpShardHandle` for cross-thread transfer.

`HioMpListener::plan(addr, port_cnt, cfg)` records only the binding plan; `accept` binds the ports inside the hio runtime and returns a server-side `HioMpConn<HioUdpLink>`; `plan_addr_li` reuses a specified address.

### Shared session handle `MpSessionHandle`

Both `HioMpConn` and `MuxSessionHandle` reuse `MpSessionHandle` via `Deref`, so stream, datagram, handshake, and stats methods are implemented only once:

- `open_stream` / `send` / `recv`: Reliable stream.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: Unreliable datagram.
- `close`: Graceful shutdown.
- `wait_established` / `is_established`: Wait for or check handshake completion.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: Statistics and path snapshots.
- `handle()`: Obtain the `MpShardHandle`.

### `MpShardHandle`

A bounded handle bridging cross-core coroutines and the reactor, supporting `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, datagram send/receive, and `close`. It prevents carrying `Rc<RefCell<_>>` session state out of the reactor thread.

### `HioMpMux` and `MuxSessionHandle`

`HioMpMux` multiplexes a shared UDP port and one TCP listen port by obfuscated session ID:

- `new(udp_li, tcp_listener_li)`: launches the single-threaded multiplexer.
- `register(key, cfg)`: registers a session with an `ObfsKey`; returns a `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: attaches a roaming or fallback carrier to an existing session.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: control-plane queries.
- `send_punch`: emits an obfuscated hole-punching probe from the shared UDP socket.
- `dial_mux_tcp`: dials the peer's shared TCP listen port and completes authentication.

`MuxSessionHandle` is a registered single-session handle within `HioMpMux`:

- `session_id()`: The registered session ID.
- `path_cnt()`: Current path count registered through the multiplexer.
- All remaining stream, datagram, handshake, and stats methods reuse `MpSessionHandle` via `Deref`.

`mux_driver_cfg`, `mux_runtime_builder`, and `tcp_rx_cap` provide recommended server-side configurations.

### Hole-Punching Host

`HioPunchHost` implements `PunchHost` from [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) and provides UDP binding, port pools, TCP simultaneous open, sleep, and clock, enabling punching strategies to run directly on real sockets.

`ObfsPunchHost::new(key, dir_client)` wraps [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) on top, making all punching strategies work transparently over obfuscated links; `new_aead256` uses a directional AES-256-GCM key.

### Related Crates

- [hio](https://atomgit.com/net3/hio): underlying completion-based async runtime and sockets.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): multipath protocol state machine.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): link abstraction and buffer traits.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): obfuscation and AEAD wrappers.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): hole-punching strategies and coordination.

## Performance Benchmark Details

${ ./bench/detail.md }
