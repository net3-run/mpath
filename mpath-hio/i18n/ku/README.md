# Perçeya adaptasyona veguhastina pir-mesref li ser hio

`mpath-hio` sesyonên sans-I/O yên [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) bi runtime-a [hio](https://atomgit.com/net3/hio) ve girêdide.

Yek kera reactor rewşa sesyonê digire, carî kerên şandin û wergirtinê girêdanên jêrîn destnûşîn dikin, bangkerên navbera-xetan bi desteka parçeya sînordar bi reactor re têkiliyê dikin. Ev crate tenê adaptasyonê dike: pool-a rûpelên bê-berhevdan, bargeyên UDP/TCP, multiplexing-a portên hevpar û mêzvana perçevana NAT, runtime û schedule-a hio nayên dubarekirin.

## Berawirdkirina performansê

${ ./bench/overview.md }

## Bikaranîn û interface

```rust
//! Nûnêrî: li ser runtime-a hio sesyonek UDP-yê bi du girêdan û pir-mesref çêkirin û yek stream veguhastin.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Rêvebir li ser port-a 0 du girêdanên UDP bind dike; port-a rastîn tenê piştî accept tê girtin
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Klien bi heman addr du girêdan bind dike û bi rênasiya rastîn a rêvebirê du mesrefên simetrîk çêdike
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Yek stream a rêzkirî û lezgirtî vedibe, piştî şandinê bi FIN berhema nivîsînê dixe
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
    println!("{} byte hate wergirtin", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Koda tevahî li [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs) dîtin.

### `SlabPage` û `LocalSlabPool`

`SlabPage` rûpeleke vegerandbar e ji arena-xeta herêmî, `SLAB_CAP` 2 KiB e. `mpath_link::OwnedBuf` dikişîne û bi kursora serê ve cihê hiştî tomar dike:

- `clear` / `copy_from` / `try_copy_from`: heman beşa bîrê xweşîbînê dubare nivîsîn.
- `reserve_head` / `advance` / `unadvance`: li ser girêdanê li cih xwe serê zêdekirin, rakirin; bar nayê veguhastin.
- `prepare_for_rx` / `prepare_len`: berî wergirtinê dirêjahî û navbera nivîsbarê baştir kirin.

`LocalSlabPool::new(prealloc)` arena-ya pêşîn dabeş dike, `take` rûpelê bingehîn digire, `take_for(cap)` rûpelê herî biçûk ê ku `cap` tê de dihêle digire, `SlabPage` bi `Drop` ve rasterast bo poolê vedigere, `trim_idle_rss` dema bêkarê rûpelên fîzîkî ji bo sîstemê vedigerîne.

### Bargeyên UDP û TCP

`HioUdpLink` socket-a UDP-yê ya baştirkirî li dor ve dixe, `AsyncLink<SlabPage>` dikişîne:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: yek socket an pool-a portên bi rêz.
- `bind_reuse_port`: ji bo carî worker-ên pir-tekir heman port parve bikin; kernelê li gorî her stream şîrîn dike.
- Dema çêkirinê GSO û `UDP_GRO` ya Linux tê xwestin; `with_mtu` MTU-yê mesrefa ragihandî bi hevber dide.
- `set_ttl` TTL-a IPv4 an jî hejmarê qerçemên IPv6 dixe, `set_ecn` nîşana ECN-a derketinê guherand.

`TcpLink` stream-a bawerbijînê bi parçeykirina `[u16_be dirêjahî | bar]` pêşkêş dike, `LinkCaps::RELIABLE_STREAM` ragihîne û bi serê 2 byte-î hiştî û adaptasyona bufferê `BytesMut`-ê bê-berhevdan parçeykirina şandin û wergirtinê piştgirî dike (herwiha `recv_frame_bytes_mut` rasterast frame-a `BytesMut`-ê kontrolbar ji qut dike). `connect` girêdanê çêdike, `connect_reuse` û `sim_open_reuse` vekirina heman-dem a TCP-yê piştgirî dikin, `TcpListener::bind` û `accept` girêdanan qebûl dikin. `TcpError` û `TcpResult` xetayan kom dikin.

### `HioMpConn` û `HioMpListener`

`HioMpConn` desteka girêdana yek-sesyonê ye; reactor-a jêrîn heta girtinê dest bi çalakiya xwe dike:

- `connect(link_li, peer_addr_li, cfg)`: kera kliyentê; mesref bi cotên `(link, peer_addr)` têne çêkirin.
- `listen(link_li, cfg)`: rêvebir li ser girêdanên veqetandî sesyon çêdike.
- `from_punched(role, path_li, cfg)`: rasterast `PunchedPath` a ji perçevana NAT bikar tîne; rêzberiya herêmî-dûr yek-bi-yekê diparêze.
- `handle()`: `&MpShardHandle` a worker-a navbera-tekir digire.
- `local_addr_li()`: rênasiyên bind a girêdanên jêrîn.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: mesrefan bi lez bo sesyona çalak zêde dike.
- `path_delivered_li()` / `path_rx_byte_li()`: byte-an acked/RX-ê bi hevber li ser her mesref.
- `telemetry()`: desteka xwendina telemetry ya bê-xwedî.
- `into_handle()`: destekê xweşdide, `MpShardHandle` digire da ku navbera-xetan veguhe.

`HioMpListener::plan(addr, port_cnt, cfg)` tenê plana bindê tomar dike; dema `accept`ê li hundir runtime-a hio portê dabeş dike û `HioMpConn<HioUdpLink>`-a rêvebirê vedigerîne; `plan_addr_li` addr-ê diyarkirî vegerandbar dike.

### Desteka sesyona hevpar `MpSessionHandle`

`HioMpConn` û `MuxSessionHandle` herdu bi `Deref` ve `MpSessionHandle` parve dikin; rêbaza stream, datagram, handshake û îstatîstîk tenê yek car tê amadekirin:

- `open_stream` / `send` / `recv`: stream-a bawerbijîn.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: datagram-a ne-bawerbijîn.
- `close`: girtina xweş.
- `wait_established` / `is_established`：Li bend tevahîbûna destpêkirina têkiliyê an kontrolkirina wê ye.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`：Statîstîk û wêneya kêliyê ya rêçê.
- `handle()`：`MpShardHandle` bi dest bixe.

### `MpShardHandle`

Handleya bi sînor e ku di navbera korûtînên çend-koor û reactor de ye; `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, şandin û wergirtina datagraman û `close` piştgirî dike. Ew pêşî li derxistina rewşa danûstandinê ya `Rc<RefCell<_>>` ji têreya reactor digire.

### `HioMpMux` û `MuxSessionHandle`

`HioMpMux` li gorî ID-ya danûstandinê ya şîfrekirî portên UDP yên hevpar û portek TCP ya guhdarîker ji nû ve bi kar tîne:

- `new(udp_li, tcp_listener_li)`：multiplexerê yek-têre dest pê bike.
- `register(key, cfg)`：danûstandinê bi `ObfsKey` qeyd bike û `MuxSessionHandle` vegerîne.
- `attach_udp_link` / `attach_tcp_link`：veşartina gerok an paşveçûnê bi danûstandineke heyî ve girê bide.
- `unregister`、`has_session`、`session_cnt`、`udp_addr_li`、`udp_port_li`、`tcp_port_li`：pirsînên aliyê rêveberiyê.
- `send_punch`：ji socketa UDP ya hevpar pakêta keşfandina derbê ya şîfrekirî bişîne.
- `dial_mux_tcp`：li portê guhdarîker ê TCP yê hevpar ê aliyê din telefon bike û piştrastkirinê temam bike.

`MuxSessionHandle` handleya danûstandineke yekane ye ku di `HioMpMux` de hatiye qeydkirin:

- `session_id()`：hejmara danûstandina qeydkirî.
- `path_cnt()`：hejmara rêçên heyî yên ku bi multiplexerê re hatine qeydkirin.
- Rêbazên din ên herikînê, datagraman, destpêkirina têkiliyê û statîstîkê bi rêya `Deref` `MpSessionHandle` ji nû ve bi kar tînin.

`mux_driver_cfg`、`mux_runtime_builder` û `tcp_rx_cap` mîhengên pêşniyarkirî yên aliyê serverê didin.

### Mijdara derbê

`HioPunchHost` `PunchHost` ya [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) pêk tîne; girêdana UDP, koma portan, vekirina hevdem a TCP, xew û saetê peyda dike, da ku stratejiyên derbê rasterast li ser socketên rastîn bixebitin.

`ObfsPunchHost::new(key, dir_client)` li ser wê qateke din a [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) dipêçe, da ku hemû stratejiyên derbê bi awayekî zelal li ser têkiliyên şîfrekirî bixebitin; `new_aead256` mifteya AES-256-GCM ya alişkî bi kar tîne.

### Crateyên têkildar

- [hio](https://atomgit.com/net3/hio)：runtime-a asenkron a bingehîn a bi temamkirinê û socket.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：makîneya rewşê ya protokola çend-rêçan.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：abstraksiyona têkiliyê û trait-a tamponê.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)：şîfrekirin û pakêtkirina AEAD.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：stratejiyên derbê û hevahengkirin.

## Hûrguliyên nirxandina performansê

${ ./bench/detail.md }
