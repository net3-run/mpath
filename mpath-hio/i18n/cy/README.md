# Haen addasu trawsprynu aml-lôn yn seiliedig ar hio

`mpath-hio` yn cysylltu sesiynau sans-I/O [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) â'r amser-rhedfu [hio](https://atomgit.com/net3/hio).

Mae tasg un reactor yn cadw cyflwr y sesiwn; mae nifer o dasgau anfon a derbyn yn gywiro'r lînau is-llorweddol; ac mae galwyr croes-linyn yn cyfathrebu â'r reactor drwy lawndal sleis ffiniedig. Mae'r crate hwn yn gweithredu fel addasu yn unig: poel tudalennau sero-copi, caryddion UDP/TCP, aml-lwyfanio porthau rhannedig a gwestaiwr taro dylun — heb ail-destun amser-rhedfu na chynllunio hio.

## Cymhareb perfformiad

${ ./bench/overview.md }

## Defnydd a rhyngwyneb

```rust
//! Dangos sefydlu sesiwn aml-lôn UDP dwyolwg ar amser-rhedfu hio a throsglwyddo llif un.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Mae'r gwasanaethwr yn cysylltu dau lôn UDP ar borth 0; dim ond ar ôl accept mae'n defnyddio porth go iawn
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Mae'r cwsmer yn cysylltu dau lôn ar yr un cyfeiriad, ac yn sefydlu dau lôn cymesur gyda chyfeiriadau go iawn y gwasanaethwr
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Agor llif torddigid cyflym; ar ôl anfon, cau cyfeiriad ysgrifennu gyda FIN ar unwaith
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
    println!("Derbynnwyd {} ebit", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Gweld y cod cyfan yn [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` a `LocalSlabPool`

Mae `SlabPage` yn dudalen ail-ddefnyddiad o arena lleol i'r linyn; mae `SLAB_CAP` yn 2 KiB. Mae'n gweithredu `mpath_link::OwnedBuf` ac yn defnyddio cyffyrdd pen i gofnodi gofod arbedig:

- `clear` / `copy_from` / `try_copy_from`: ail-ysgrifennu cynnwys gyda'r un bloc o gofid.
- `reserve_head` / `advance` / `unadvance`: ychwanegu neu dynnu pen ar y lle olfyn ar y lôn, heb symud llwythol.
- `prepare_for_rx` / `prepare_len`: trefnu hyd a chyfnod ysgrifennadwy cyn derbyn.

`LocalSlabPool::new(prealloc)` yn cyn-ildio'r arena; `take` yn cymryd tudalen ddigwydd; `take_for(cap)` yn cymryd y dudalen fachaf sy'n gallu cymryd `cap`; `SlabPage` yn dychwelyd i'r poel ar unwaith wrth `Drop`; `trim_idle_rss` yn dychwelyd tudalennau ffisegol i'r system pan fo'n wag.

### Caryddion UDP a TCP

`HioUdpLink` yn pacio sget UDP wedi'i optimeiddio, yn gweithredu `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: un sget neu poel porthau secwensiol.
- `bind_reuse_port`: can i werthus gweithwyr lluos-chn rhannu'r un porth, gan gadael i'r cnwl gael gweithredu'n ôl i'r llif.
- Ar adeiladu, yn archwilio GSO a `UDP_GRO` Linux; `with_mtu` yn tawarhebu MTU lôn a gyhoeddwyd.
- `set_ttl` yn gosod TTL IPv4 neu nifer nwyddau IPv6; `set_ecn` yn newid marc ECN allgofn.

`TcpLink` yn darparu llif dibynadwy gyda fframio `[u16_be hyd | llwythol]`, yn hysbysu `LinkCaps::RELIABLE_STREAM` ac yn cefnogi anfon a derbyn fframau drwy ben 2 ebit arbedig a phoel addasu `BytesMut` sero-copi (hefyd yn darparu `recv_frame_bytes_mut` i dori ffram `BytesMut` rheoladwy'n uniongyrchol). `connect` yn sefydlu lôn; `connect_reuse` a `sim_open_reuse` yn cefnogi agor TCP ar yr un pryd; `TcpListener::bind` a `accept` yn derbyn cysylltiadau. `TcpError` a `TcpResult` yn crynhoi gwallau.

### `HioMpConn` a `HioMpListener`

`HioMpConn` yw lawndal cysylltiad sesiwn unig; mae'r reactor is-llorweddol yn parhau i weithredu hyd nes cau:

- `connect(link_li, peer_addr_li, cfg)`: dialu cwsmer, lônau wedi'u sefydlu mewn parau yn ôl `(link, peer_addr)`.
- `listen(link_li, cfg)`: yn sefydlu sesiwn gwasanaethwr ar lôn wedi'i chysylltu.
- `from_punched(role, path_li, cfg)`: defnyddio `PunchedPath` a gafwyd drwy daro dylun yn uniongyrchol, gan gadw cymesuredd un-i-un rhwng lleol a bell.
- `handle()`: cael `&MpShardHandle` ar gyfer gweithiwr croes-chn.
- `local_addr_li()`: cyfeiriad cysylltiad y lôn is-llorweddol.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: ychwanegu llôn ar y lle i sesiwn ar waith.
- `path_delivered_li()` / `path_rx_byte_li()`: cronni ebytau acked / RX fesul llôn.
- `telemetry()`: lawndal darllen teledu heb dal.
- `into_handle()`: defnyddio'r lawndal, cymryd `MpShardHandle` er mwyn symud croes-linyn.

`HioMpListener::plan(addr, port_cnt, cfg)` yn cofnodi cynllun cysylltu yn unig; ar `accept` yn cysylltu porth o fewn amser-rhedfu hio ac yn dychwelyd `HioMpConn<HioUdpLink>` gwasanaethwr; gall `plan_addr_li` ail-ddefnyddio cyfeiriad penodol.

### Lawndal sesiwn rhannedig `MpSessionHandle`

`HioMpConn` a `MuxSessionHandle` yn ail-ddefnyddio `MpSessionHandle` drwy `Deref`; gwnaethpwyd dullau llif, datagramau, dwylo a chanfod unwaith yn unig:

- `open_stream` / `send` / `recv`: llif dibynadwy.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: datagramau an-ddibynadwy.
- `close`: cau hyblyg.
- `wait_established` / `is_established`：arhos neu ymchwilio a yw'r handshake wedi'i gwblhau.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`：stadegau a snewiad llwybr.
- `handle()`：cael `MpShardHandle`.

### `MpShardHandle`

Handle cyfyngedig rhwng corotinau traws-gron a reactor, sy'n cefnogi `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, anfon a derbyn datagramau a `close`. Mae'n osgoi cario cyflwr sesiwn `Rc<RefCell<_>>` allan o wreg reactor.

### `HioMpMux` a `MuxSessionHandle`

Mae `HioMpMux` yn ailddefnyddio port UDP cydweithredol a phort gwrando TCP unigol yn ôl ID sesiwn wedi'i obffysio:

- `new(udp_li, tcp_listener_li)`：dechrau multiplexer un-wreg.
- `register(key, cfg)`：cofnodi sesiwn gyda `ObfsKey`, gan ddychwelyd `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`：gysylltu cludwr crwydro neu ad-dro â sesiwn presennol.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`：ymholiadau ar yr haen reoli.
- `send_punch`：anfon pecyn archwilio tocio dolenni wedi'i obffysio o'r socket UDP cydweithredol.
- `dial_mux_tcp`：dialio at y port gwrando TCP cydweithredol ar y pen arall a chwblhau'r dilysiad.

`MuxSessionHandle` yw handle sesiwn unigol wedi'i gofnodi o fewn `HioMpMux`:

- `session_id()`：rhif y sesiwn wedi'i gofnodi.
- `path_cnt()`：nifer y llwybrau cyfredol wedi'u cofrestru drwy'r multiplexer.
- Mae'r gweddill o ddulliau llif, datagram, handshake a stats yn ailddefnyddio `MpSessionHandle` drwy `Deref`.

Mae `mux_driver_cfg`, `mux_runtime_builder` a `tcp_rx_cap` yn darparu'r gosodiadau argymelledig ar ochr y gwasanaeth.

### Gwesteiwr tocio dolenni

Mae `HioPunchHost` yn gweithredu `PunchHost` [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), gan darparu rhwymo UDP, pwll portau, agoriad cydamserol TCP, cysgu a chloc, fel bod strategaethau tocio dolenni yn gallu rhedeg yn uniongyrchol ar socedau go iawn.

Mae `ObfsPunchHost::new(key, dir_client)` yn ychwanegu haen [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) ar ei ben, gan adael i bob strategaeth tocio dolenni weithio'n tryloyw ar linellau obffysedig; mae `new_aead256` yn defnyddio allwedd AES-256-GCM cyfeiriadol.

### Crateiau perthnasol

- [hio](https://atomgit.com/net3/hio)：amser weithred asyncronol cyflawn a chlychau soced ar y lefel isaf.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：peiriant cyflwr protocol aml-lwybr.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：hychliad cysylltiad a traitiau byfferio.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)：obffysio a phacio AEAD.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：strategaethau a chydlynu tocio dolenni.

## Manylion gwerthusiad perfformiad

${ ./bench/detail.md }
