# hio මත පදනම් වූ බහුමාර්ග සම්ප්‍රේෂණ අනුවර්තන ස්තරය

`mpath-hio` මඟින් sans-I/O හි [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) සැසිය [hio](https://atomgit.com/net3/hio) ධාවන කාලයට සම්බන්ධ කරයි.

reactor කාර්යයක් සැසි තත්ත්වය රඳවා ගනී, යැවීම්-ලැබීම් කාර්යයන් කිහිපයක් පහළ සබැඳි මෙහෙයවයි, ත්‍රෙඩ් හරහා කැඳවන පාර්ශ්වය සීමාසහිත ෂාඩ් හැන්ඩල් මගින් reactor සමඟ සන්නිවේදනය කරයි. මෙම crate එක අනුවර්තනය පමණක් සිදු කරයි: ශුන්‍ය-පිටපත් පිටු තටාකය, UDP/TCP වාහක, හවුල් පෝට් බහුවිධකරණය සහ පන්චින්ග් සත්කාරකය; hio හි ධාවන කාලය සහ කාලසටහන්කරණය නැවත ක්‍රියාත්මක නොකරයි.

## කාර්යසාධන සංසන්දනය

${ ./bench/overview.md }

## භාවිතය සහ අතුරුමුහුණත්

```rust
//! hio ධාවන කාලය මත ද්වි-සබැඳි UDP බහුමාර්ග සැසියක් ස්ථාපිත කර එක් ප්‍රවාහයක් සම්ප්‍රේෂණය කරන ආකාරය නිරූපණය කරයි.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // සේවාදායකය පෝට් 0 මත UDP සබැඳි දෙකක් බන්ධනය කරයි; accept කිරීමෙන් පසුව පමණක් සැබවින්ම පෝට් එක අත්පත් කර ගනී
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // පාරිභෝගිකයා එකම ලිපිනයේ සබැඳි දෙකක් බන්ධනය කර, සේවාදායකයේ සැබෑ ලිපිනය සමඟ සමමිතික මාර්ග දෙකක් ස්ථාපිත කරයි
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // පිළිවෙළ සහිත අධිවේගී ප්‍රවාහයක් විවෘත කර, යවා වහාම FIN සමඟ ලිවීමේ දිශාව වසා දමයි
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
    println!("{} බයිට් ලැබුණි", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

සම්පූර්ණ කේතය [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs) හි බලන්න.

### `SlabPage` සහ `LocalSlabPool`

`SlabPage` යනු thread-local arena වෙතින් ලබාගත් නැවත භාවිත කළ හැකි පිටුවකි; `SLAB_CAP` යනු 2 KiB වේ. එය `mpath_link::OwnedBuf` ක්‍රියාත්මක කරන අතර, හෙඩර් කර්සරයක් මගින් වෙන් කළ ඉඩ ප්‍රමාණය වාර්තා කරයි:

- `clear` / `copy_from` / `try_copy_from`: එකම මතක කොටස නැවත භාවිත කරමින් අන්තර්ගතය නැවත ලියයි.
- `reserve_head` / `advance` / `unadvance`: සබැඳිය මතම හිස එකතු කරයි, හිස ඉවත් කරයි, payload එක ගෙන යන්නේ නැත.
- `prepare_for_rx` / `prepare_len`: ලබාගැනීමට පෙර දිග සහ ලිවිය හැකි පරාසය සකසයි.

`LocalSlabPool::new(prealloc)` මඟින් arena කල්තියා වෙන් කරයි, `take` මඟින් පෙරනිමි පිටුව ලබාගනී, `take_for(cap)` මඟින් `cap` එක තුළ තැබිය හැකි කුඩාම පිටුව ලබාගනී, `SlabPage` එක `Drop` සමඟ වහාම pool එකට ආපසු ලබා දේ, සහ `trim_idle_rss` මඟින් නිශ්චල වේලාවේදී භෞතික පිටු පද්ධතියට ආපසු ලබා දේ.

### UDP සහ TCP වාහක

`HioUdpLink` මඟින් tune කරන ලද UDP socket එකක් ආවරණය කරන අතර, `AsyncLink<SlabPage>` ක්‍රියාත්මක කරයි:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: තනි socket එකක් හෝ අනුක්‍රමික පෝට් pool එකක්.
- `bind_reuse_port`: බහු-ඛේද්‍ර worker සඳහා එකම අග්‍රය බෙදාගෙන, න්‍යෂ්ටිය විසින් ප්‍රවාහය අනුව බෙදා හැරේ.
- නිර්මාණය වන විට GSO සහ Linux `UDP_GRO` හඳුනා ගනී; `with_mtu` ඉදිරිපත් කළ පාරිභාහික MTU ආවරණය කරයි.
- `set_ttl` IPv4 TTL හෝ IPv6 පනිනුම් ගණන සකසයි, `set_ecn` පිටත්ව යන ECN ලකුණු මාරු කරයි.

`TcpLink` `[u16_be දිග | භාර]` භේදන සහිත විශ්වාසදායක ප්‍රවාහයක් ලබා දෙයි, `LinkCaps::RELIABLE_STREAM` නිවේදනය කර 2-බයිට සැරසුම් හිස සහ ශුන්‍ය-පිටපත් `BytesMut` සුදුස්නී බෆරයෙන් භේදන යැවීම/පිළිගැනීම සහාය කරයි (වෙනත් `recv_frame_bytes_mut` මගින් පාලනය කළ හැකි `BytesMut` භේදනය සෘජුව කපා ගනී). `connect` සම්බන්ධතාවය ගොඩනගයි, `connect_reuse` සහ `sim_open_reuse` TCP සමගාමී විවෘත කිරීම සහාය කරයි, `TcpListener::bind` සහ `accept` සම්බන්ධතා පිළිගනී. `TcpError` සහ `TcpResult` දෝෂ සංග්‍රහණය කරයි.

### `HioMpConn` සහ `HioMpListener`

`HioMpConn` එකතැන සැසි සම්බන්ධතා හැන්ඩ්ල් වන අතර, පාදම රීඇක්ටර් වසා දැමීමට තෙක් ධාවනයට පවතී:

- `connect(link_li, peer_addr_li, cfg)`: පාරිභාහික ඩයාල්, පාරිභාහිකය `(link, peer_addr)` යුගලයක් ලෙස ගොඩනැගේ.
- `listen(link_li, cfg)`: සේවාදායකය බැන්ඩ් කළ පාරිභාහිකය මත සැසියක් ගොඩනගයි.
- `from_punched(role, path_li, cfg)`: හිස්-කර-කිරීමෙන් ලද `PunchedPath` සෘජුව භාවිතා කර, ස්තානීය සහ දුරස්ථ අතර එක-එක අනුරූපය පවත්වා ගනී.
- `handle()`: අතුරු-ඛේද්‍ර worker හි `&MpShardHandle` ලබා ගනී.
- `local_addr_li()`: පාදම පාරිභාහිකය බැන්ඩ් කළ ලිපිනය.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: ධාවනය වන සැසියට සජීවීව පාරිභාහික එකතු කිරීම.
- `path_delivered_li()` / `path_rx_byte_li()`: පාරිභාහිකයකුදුට acked / RX බයිට ගණනය.
- `telemetry()`: අප්‍රතිභා telemetry හැන්ඩ්ල්.
- `into_handle()`: හැන්ඩ්ල් පරිභෝජනය කර, `MpShardHandle` අතුරු-ආච්චිය ගෙන යාමට ගෙන යයි.

`HioMpListener::plan(addr, port_cnt, cfg)` බැන්ඩ් සැලැස්ම පමණක් ඡේදනය කරයි, `accept` වන විට hio runtime තුළ අග්‍ර බැන්ඩ් කර සේවාදායක `HioMpConn<HioUdpLink>` පැමිණවයි; `plan_addr_li` නියමිත ලිපිනය නැවත භාවිතා කළ හැක.

### බෙදාගන්නා සැසි හැන්ඩ්ල් `MpSessionHandle`

`HioMpConn` සහ `MuxSessionHandle` දෙකම `Deref` හරහා `MpSessionHandle` නැවත භාවිතා කරයි, ප්‍රවාහ, දත්තපත්‍රිකා, හසු වීම සහ සංඛ්‍යාලේඛන ක්‍රියාමාර්ග එකවර පමණක් ක්‍රියාත්මක වේ:

- `open_stream` / `send` / `recv`: විශ්වාසදායක ප්‍රවාහය.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: අවිශ්වාසදායක දත්තපත්‍රිකා.
- `close`: සුහද වසැකය.
- `wait_established` / `is_established`：හන්ඩ්‍ෂේක් සම්පූර්ණ වීමට රැඳීම හෝ විමසීම.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`：සංඛ්‍යාලේඛන සහ පථ ස්නාපෂෝට්.
- `handle()`：`MpShardHandle` ලබා ගැනීම.

### `MpShardHandle`

පරිගණක-කෝර් කෝරූටින් සහ reactor අතර සීමිත හැඳුනුම්පත, `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, දත්තග්‍රාම මාර්දනය/ලැයිගානය සහ `close` සහාය කරයි. එය `Rc<RefCell<_>>` සැසි අවස්ථාව reactor thread එකෙන් පිටතට ගෙන යෑම වළක්වයි.

### `HioMpMux` සහ `MuxSessionHandle`

`HioMpMux` සංකීර්ණකළ සැසි ID අනුව share කරන UDP port සහ TCP listen port එකක් යළි භාවිතා කරයි:

- `new(udp_li, tcp_listener_li)`：single-threaded බහුමාර්ගකරණයක් සිදු කරයි.
- `register(key, cfg)`：`ObfsKey` මගින් සැසියක් ලියාපදිංචි කර `MuxSessionHandle` ආපසු ලබා දෙයි.
- `attach_udp_link` / `attach_tcp_link`：roaming හෝ fallback carrier එක existing සැසියකට සම්බන්ධ කරයි.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`：පාලන මට්ටම් විමසාබලා බැලීම්.
- `send_punch`：share කරන UDP socket එකෙන් සංකීර්ණකළ hole-punch probe packet එකක් යවයි.
- `dial_mux_tcp`：ප්‍රතිවිරුද්ධ පාර්ශ්වයේ share කරන TCP listen port එකට dial කිරීම සහ authentication සම්පූර්ණ කිරීම.

`MuxSessionHandle` යනු `HioMpMux` තුළ ලියාපදිංචි single-session හැඳුනුම්පතයි:

- `session_id()`：ලියාපදිංචි සැසි අංකය.
- `path_cnt()`：බහුමාර්ගකරණය හරහා register කරන present පථ ගණන.
- අනෙක් stream, datagram, handshake සහ stats methodology `Deref` මගින් `MpSessionHandle` යළි භාවිතා කරයි.

`mux_driver_cfg`, `mux_runtime_builder` සහ `tcp_rx_cap` server-side නිර්දේශිත configuration සපයයි.

### hole-punch host

`HioPunchHost` [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) හි `PunchHost` implement කරයි, UDP bind, port pool, TCP simultaneous open, sleep සහ clock සපයා hole-punch strategy නැවත real socket මත direct ක්‍රියාත්මක විය හැකි වන පරිදි.

`ObfsPunchHost::new(key, dir_client)` ඉහත [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) තවත් layer එකක් wrap කරයි, hole-punch strategies සියල්ල obfuscated link මත transparently operate වන පරිදි; `new_aead256` directional AES-256-GCM key භාවිතා කරයි.

### related crate

- [hio](https://atomgit.com/net3/hio)：low-level completion-based async runtime සහ socket.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：බහුපථ ප්‍රොටෝකෝලය ස්ථිති යන්ත්‍රය.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：link abstraction සහ buffer trait.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)：obfuscation සහ AEAD wrapping.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：hole-punch strategy සහ coordination.

## ප්‍රතිකාර්ය ඇගයීම් විස්තර

${ ./bench/detail.md }
