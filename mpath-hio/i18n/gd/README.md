# Slàigh acair gluaisaid iomadh-slighe stèidhichte air hio

`mpath-hio` a' ceangal co-theacsa sans-I/O [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) ri runtime [hio](https://atomgit.com/net3/hio).

Bidh tasg reactor a' gleachdadh staid a' cho-theacsa; tha grunn thasan cur is faichead a' brosnachadh ceanglaichean bun-ùir; tha luchd-churaidh eadar-snaithne a' cumail coimhead ris an reactor tro làmh-roinn cunnradh. Tha am crate seo a' dèanamh acair a-mhàin: poball leudhan gun choipeadh, gaoirean UDP/TCP, multiplexing pòran co-roinnte is còmhlan-cluasadh-toll, gun a bhith a' cur an còmhla runtime is còrdadh hio a-rithist.

## Coimeas coileanachd

${ ./bench/overview.md }

## Cleachdadh is eadaragh

```rust
//! Taisbeanadh: co-theacsa UDP dà-cheangal iomadh-slighe a chruthachadh air runtime hio is sruth a ghluasad.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Tha an t-seirbheiseach a' ceangal dà cheangal UDP air port 0; chan eil port air a ghabhail ach nuair a thig accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Tha an cleachdaiche a' ceangal dà cheangal aig an aon seòladh, a' togal dà shlighe co-thèarann le seòladh fìor an t-seirbheisaich
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Sruth àrd-astar òrdachd a phlèadh, a chur agus FIN a chur sa bhad gus an taobh sgrìobhaidh a dhùnadh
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
    println!("Chaidh {} bytes a ghabhail", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Faic an còd slàn aig [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` is `LocalSlabPool`

`SlabPage` 's e leudha ath-ghleidhidh bho arena eadar-snaithne, le `SLAB_CAP` de 2 KiB. Tha e a' cur an còmhla `mpath_link::OwnedBuf`, a' cleachdadh cùrsa ceann gus àite ro-shaor a chlàradh:

- `clear` / `copy_from` / `try_copy_from`: ath-sgrìobhadh susbaint le an aon bhloc cuimhne.
- `reserve_head` / `advance` / `unadvance`: ceann a chur ris no a thoirt air falbh aig an àite air a' cheangal, gun a bhith a' gluaisadh a' bhath-dhàta.
- `prepare_for_rx` / `prepare_len`: faigh an fhad is an raon a sgrìobhas gu math air an toiseach.

`LocalSlabPool::new(prealloc)` a' ro-ghabhail an arena, `take` a' toirt an duilleig àbhaistich, `take_for(cap)` a' toirt an duilleig as lugha as urrainn `cap` a chumail, `SlabPage` a' tilleadh sa bhad dhan phoill le `Drop`, `trim_idle_rss` a' tilleadh duilleagan fiosaigeach dhan t-siostam nuair a tha e falamh.

### Gaoirean UDP is TCP

`HioUdpLink` a' cuairteachadh socket UDP air a dhealbhadh, a' cur an còmhla `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: aon socket no poball pòran seòlach.
- `bind_reuse_port`: port co-roinnte airson iomadh-obraiche nan ioma-chridhe, air a sgaradh leis a' chridhe a rèir sruthan.
- Aig cruthachadh, tha e a' sgrùdadh GSO is `UDP_GRO` Linux; `with_mtu` a' cur an àite MTU na slighe air a thòir am beachd.
- `set_ttl` a' socradh TTL IPv4 no leum-àireamh IPv6; `set_ecn` a' switchadh comharrachan ECN a-mach.

`TcpLink` a' solarachadh sruth earbsach le frèamachadh `[u16_be fad | luchd-obrach]`, ag ainmeachadh `LinkCaps::RELIABLE_STREAM` agus a' cleachdadh ceann-riaraichte 2 bhaidse agus `BytesMut` gun chopaigeadh gus taic a thoirt do chur a-steach is cur a-mach frèamach (cuideachd `recv_frame_bytes_mut` a' gearradh a-mach frèam `BytesMut` fo smachd gu dìreach). `connect` a' cruthachadh ceangal, `connect_reuse` is `sim_open_reuse` a' toirt taic do fhosgailt aig an aon àm, `TcpListener::bind` is `accept` a' gabhail ri ceanglaichean. `TcpError` is `TcpResult` a' cruinneachadh mearachdan.

### `HioMpConn` is `HioMpListener`

`HioMpConn` 's e làmh-cheangal co-theacsa aon-ainmneach; bidh an t-ìosal-reactor a' cumail a' ruith gus an tèid a dhùnadh:

- `connect(link_li, peer_addr_li, cfg)`: deàrradh a' chleachdaiche; slighean air an cruthachadh ann an pàirlean `(link, peer_addr)`.
- `listen(link_li, cfg)`: an t-seirbheiseach a' cruthachadh co-theacsa air ceangal mu thràth ceangailte.
- `from_punched(role, path_li, cfg)`: `PunchedPath` bho chluasadh-toll a chleachdadh gu dìreach, a' cumail ceangal aon-an-aon eadar an t-àite is an t-astar.
- `handle()`: `&MpShardHandle` airson obracaiche eadar-cridhe a ghabhail.
- `local_addr_li()`: seòladh ceangail a' cheangail bun-ùir.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: slighe teasa-geàrr a chur ri co-theacsa a tha a' ruith.
- `path_delivered_li()` / `path_rx_byte_li()`: suim bytes acked / RX slighe ri slighe.
- `telemetry()`: làmh-luchdadh telemetry neo-ghabhaltach.
- `into_handle()`: làmh a chur an cèill, `MpShardHandle` a ghlacadh gus eadar-snaithne a ghluasad.

`HioMpListener::plan(addr, port_cnt, cfg)` a' clàradh plean ceangail a-mhàin; nuair a thig `accept`, bidh pòran air an ceangal a-staigh runtime hio agus thèid `HioMpConn<HioUdpLink>` seirbheiseach a thilleadh; faodar seòladh sònraichte a chleachdadh a-rithist le `plan_addr_li`.

### Làmh-co-theacsa co-roinnte `MpSessionHandle`

`HioMpConn` is `MuxSessionHandle` a' cleachdadh `Deref` gus `MpSessionHandle` a chleachdadh a-rithist; dh'fhaodadh dòighean sruth, datagram, camag is staitistig a chur an còmhla aon uair:

- `open_stream` / `send` / `recv`: sruthan earbsach.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: datagraman neo-earbsach.
- `close`: dùnadh gràsmhor.
- `wait_established` / `is_established`: feitheamh no sgrùdadh air camag a chrìochnachadh.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: staitistig is deas-slighe.
- `handle()`: `MpShardHandle` a ghabhail.

### `MpShardHandle`

Làmh cunnradh eadar co-ruith eadar-cridhe is an reactor, a' cur taic ris `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, cur is faicheadh datagraman is `close`. Tha e a' seachnadh `Rc<RefCell<_>>` staid cho-theacsa a bhrosnachadh a-mach à snàithne an reactor.

### `HioMpMux` is `MuxSessionHandle`

`HioMpMux` a' cur pòran UDP co-roinnte is aon phort nasgaidh TCP air dòigh a rèir ID co-theacsa fhalgait:

- `new(udp_li, tcp_listener_li)`: multiplexer aon-snaithne a thòiseachadh.
- `register(key, cfg)`: co-theacsa a chlàradh le `ObfsKey`, `MuxSessionHandle` a thilleadh.
- `attach_udp_link` / `attach_tcp_link`: gaoir ruith no luath a cheangal ri co-theacsa a tha ann mu thràth.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: sgrùdaidhean riaghlaidh.
- `send_punch`: pàcaid sgrùdaidh toll-chluasadh fhalgait a chur bho socket UDP co-roinnte.
- `dial_mux_tcp`: deàrradh gu port nasgaidh TCP co-roinnte an dà eile agus dearbhadh a chrìochnachadh.

`MuxSessionHandle` 's e làmh aon-cho-theacsa a chaidh a chlàradh a-staigh `HioMpMux`:

- `session_id()`: àireamh an cho-theacsa a chaidh a chlàradh.
- `path_cnt()`: àireamh slighean sa bhad tro an multiplexer.
- Tha na dòighean eile sruth, datagram, camag is staitistig a' cleachdadh `Deref` gus `MpSessionHandle` a chleachdadh a-rithist.

`mux_driver_cfg`, `mux_runtime_builder` is `tcp_rx_cap` a' toirt seachad sònrachadh a tha air a mholadh don t-seirbheiseach.

### Còmhlan-cluasadh-toll

`HioPunchHost` a' cur an còmhla `PunchHost` bho [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), a' toirt seachad ceangal UDP, poball pòran, TCP aon-àm, cnap is uaireadair, gus leanaidh toll a chleachdadh gu dìreach air socket fìor.

`ObfsPunchHost::new(key, dir_client)` a' còmhdach còmhlan [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) air a' mhumhla seo, gus gach leanaidh toll a dhèanamh ag obair gu follaiseach air ceangal fhalgait; `new_aead256` a' cleachdadh iuchdar cùl-fhreagarrach AES-256-GCM.

### Crates buntainneach

- [hio](https://atomgit.com/net3/hio): runtime asynchronach crìochnachaidh bun-ùir is socket.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): einnsean staid phròtacail iomadh-slighe.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstract ceangal is trait buabhair.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): fhalgach is lìonadh AEAD.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): leanaidhean toll-chluasadh is co-chòrdadh.

## Mion-fhiosrachadh deuchainn coileanachd

${ ./bench/detail.md }
