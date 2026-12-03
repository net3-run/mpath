# Multi-Path Transport Adaptation Layer na base sa hio

`mpath-hio` ay nag-uugnay ng sans-I/O [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) session sa [hio](https://atomgit.com/net3/hio) runtime.

Isang reactor task ang may hawak ng session state, ilang I/O tasks ang pampapatakbo ng mga underlying link, at ang mga cross-thread caller ay nag-uugnayan sa reactor sa pamamagitan ng bounded shard handles. Ang crate na ito ay adaptasyon lamang: zero-copy page pool, UDP/TCP carriers, shared port multiplexing, at punch host — hindi muling-inabot ang runtime at scheduling ng hio.

## Paghahambing ng Performance

${ ./bench/overview.md }

## Paggamit at API

```rust
//! Demo: pagtatayo ng dual-link UDP multi-path session sa hio runtime at pagpapadala ng isang stream.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Ang server ay bumubuo ng dalawang UDP link sa port 0; sa pag-accept lamang ang tunay na pag-okupar ng port
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Ang client ay bumubuo ng dalawang link sa iisang address, at gumagamit ng actual address ng server para sa symmetric na dalawang path
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Buksan ang isang ordered high-speed stream, pagsumite agad, at isara ang write direction gamit ang FIN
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
    println!("Natanggap ang {} bytes", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Kumpletong code ay makikita sa [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` at `LocalSlabPool`

`SlabPage` ay reusable na page mula sa thread-local arena, ang `SLAB_CAP` ay 2 KiB. Ito ay nag-implement ng `mpath_link::OwnedBuf`, at gumagamit ng head cursor para sa reserved space:

- `clear` / `copy_from` / `try_copy_from`: ginagamit ang iisang memory block para i-rewrite ang content.
- `reserve_head` / `advance` / `unadvance`: in-place na pagdadagdag at pagtatanggal ng header sa link, walang paglipat ng payload.
- `prepare_for_rx` / `prepare_len`: pagsasaayos ng haba at writable range bago ang reception.

`LocalSlabPool::new(prealloc)` ay nagpapaalaga ng arena sa unahan, `take` ay kumuha ng default na page, `take_for(cap)` ay kumuha ng pinakamaliit na page na kakayanang maglalaman ng `cap`, ang `SlabPage` ay agad na ibinabalik sa pool kapag napatupad ang `Drop`, ang `trim_idle_rss` ay ibinabalik ang mga physical page sa sistema kapag idle.

### UDP at TCP Carriers

`HioUdpLink` ay nag-e-envelop ng isang tuned UDP socket, nag-implement ng `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: single socket o sequential port pool.
- `bind_reuse_port`: i-share ang iisang port sa mga multi-core worker, at ipinagkakaloob sa kernel ang per-flow dispatch.
- Sa pag-co-construct, sinusukat ang GSO at Linux `UDP_GRO`; `with_mtu` ay i-override ang advertised path MTU.
- `set_ttl` ay mag-set ng IPv4 TTL o IPv6 hop count, `set_ecn` ay i-toggle ang outbound ECN marking.

Ang `TcpLink` ay nagbibigay ng reliable stream na may framing base sa `[u16_be haba | payload]`, inideklara ang `LinkCaps::RELIABLE_STREAM` at isinuportahan ang zero-copy framing sa pagpadala at pagtanggap gamit ang 2-byte reserved header at `hio::buf::ByteBufMut` (karagdagang nagbibigay ng `recv_frame_bytes_mut` para direktang magslice ng kontrollable na `BytesMut` frame). Ang `connect` ay bumubuo ng link, ang `connect_reuse` at `sim_open_reuse` ay sumusuporta sa TCP simultaneous open, ang `TcpListener::bind` at `accept` ay tumatanggap ng koneksyon. Ang `TcpError` at `TcpResult` ang naglilingkod bilang error summary.

### `HioMpConn` at `HioMpListener`

`HioMpConn` ay single-session connection handle; ang underlying reactor ay tumatagal na tumatakbo hanggang sa isara:

- `connect(link_li, peer_addr_li, cfg)`: client dial, ang mga path ay nabubuo nang paired ayon sa `(link, peer_addr)`.
- `listen(link_li, cfg)`: ang server ay bumubuo ng session sa bound link.
- `from_punched(role, path_li, cfg)`: direktang gumagamit ng `PunchedPath` mula sa punch; pinapanatili ang one-to-one correspondence ng local at remote.
- `handle()`: kumuha ng `&MpShardHandle` para sa cross-core worker.
- `local_addr_li()`: bind address ng underlying link.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: hot-add ng path sa running session.
- `path_delivered_li()` / `path_rx_byte_li()`: per-path cumulative na acked / RX bytes.
- `telemetry()`: non-owning telemetry read handle.
- `into_handle()`: kumonsume ng handle; kinuha ang `MpShardHandle` para i-move sa ibang thread.

`HioMpListener::plan(addr, port_cnt, cfg)` ay nagre-record lamang ng bind plan; sa `accept` ay nagbubundar ng port sa loob ng hio runtime at nagbabalik ng server `HioMpConn<HioUdpLink>`; `plan_addr_li` ay muling gamitin ang tinatawag na address.

### Shared Session Handle `MpSessionHandle`

Ang `HioMpConn` at `MuxSessionHandle` ay parehong nagre-reuse ng `MpSessionHandle` sa pamamagitan ng `Deref`; ang mga stream, datagram, handshake, at statistics methods ay iisang beses lamang inimplement:

- `open_stream` / `send` / `recv`: reliable stream.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: unreliable datagram.
- `close`: graceful close.
- `wait_established` / `is_established`: hintayin o i-check ang kumpletong handshake.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: statistics at path snapshot.
- `handle()`: kumuha ng `MpShardHandle`.

### `MpShardHandle`

Bounded handle sa pagitan ng cross-core coroutines at reactor; sumusuporta sa `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, datagram I/O, at `close`. Iniwasan nito ang paglabas ng `Rc<RefCell<_>>` session state mula sa reactor thread.

### `HioMpMux` at `MuxSessionHandle`

`HioMpMux` ay nagre-reuse ng shared UDP port at iisang TCP listen port ayon sa obfuscated session ID:

- `new(udp_li, tcp_listener_li)`: pagsimula ng single-threaded multiplexer.
- `register(key, cfg)`: i-register ang session gamit ang `ObfsKey`; bumabalik ng `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: i-attach ang roaming o fallback carrier sa existing session.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: management plane queries.
- `send_punch`: magpadala ng obfuscated punch probe packet mula sa shared UDP socket.
- `dial_mux_tcp`: dumil sa shared TCP listen port ng kabaligtapan at kumpletuhin ang authentication.

`MuxSessionHandle` ay single-session handle na naka-register sa loob ng `HioMpMux`:

- `session_id()`: registered session number.
- `path_cnt()`: kasalukuyang bilang ng mga path na naka-registered sa mux.
- Ang iba pang stream, datagram, handshake, at statistics methods ay nagre-reuse ng `MpSessionHandle` sa pamamagitan ng `Deref`.

`mux_driver_cfg`, `mux_runtime_builder`, at `tcp_rx_cap` ay nagbibigay ng recommended server configurations.

### Punch Host

`HioPunchHost` ay nag-implement ng `PunchHost` ng [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch); nag-aalok ng UDP binding, port pool, simultaneous TCP open, sleep, at clock, upang ang mga punch strategies ay direktang maaaring tumakbo sa tunay na socket.

`ObfsPunchHost::new(key, dir_client)` ay nagdaragdag ng isa pang layer ng [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) sa kanya, upang lahat ng punch strategies ay transparent na gumagana sa obfuscated links; `new_aead256` ay gumagamit ng directional AES-256-GCM key.

### Mga kaugnay na crate

- [hio](https://atomgit.com/net3/hio): underlying completion-based async runtime at socket.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): multi-path protocol state machine.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): link abstraction at buffer traits.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): obfuscation at AEAD wrapper.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): punch strategies at coordination.

## Detalye ng Performance Benchmark

${ ./bench/detail.md }
