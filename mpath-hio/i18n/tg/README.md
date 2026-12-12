# Қабати мутобиқсозии интиқоли бисёрмаҷроӣ бар асоси hio

`mpath-hio` сессияи sans-I/O-и [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)-ро ба муҳити иҷрои [hio](https://atomgit.com/net3/hio) пайваст мекунад.

Як вазифаи reactor ҳолати сессияро нигоҳ медорад, чанд вазифаи қабулу фиристодан пайвандҳои поёнии асосиро фаъол мекунанд ва талабкунандагони байниравандӣ тавассути дастаҳои доирадори шарафӣ бо reactor муомила мекунанд. Ин crate танҳо мутобиқсозиро анҷом медиҳад: захираи саҳифаҳои бе нусхабардорӣ, воситаҳои UDP/TCP, мултиплекскории портҳои муштарак ва мизбони кушодани роҳҳо; муҳити иҷро ва ҷадвалбандии hio-ро дубора татбиқ намекунад.

## Муқоисаи самаранокӣ

${ ./bench/overview.md }

## Истифода ва интерфейсҳо

```rust
//! Намунаи ташкили сессияи бисёрмаҷроии UDP бо ду пайванд дар муҳити иҷрои hio ва интиқоли як ҷараён.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Хидматрасон дар порт 0 ду пайванди UDP-ро мепайвандад ва танҳо пас аз accept воқеан портро ишғол мекунад
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Муштарӣ ду пайвандро дар ҳамон суроға мепайвандад ва бо суроғаи воқеии хидматрасон ду роҳи симметрӣ месозад
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Як ҷараёни тартибдоштаро мекушояд, пас аз фиристодан фавран самти навиштанро бо FIN мебандад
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
    println!("{} байт қабул шуд", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Коди пурра дар [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs) ҷойгир аст.

### `SlabPage` ва `LocalSlabPool`

`SlabPage` саҳифаи такроран истифодашаванда аз arena-и маҳаллии раванд аст ва `SLAB_CAP` ба 2 KiB баробар аст. Он `mpath_link::OwnedBuf`-ро татбиқ мекунад ва бо курсори сархат фазои захирашударо сабт мекунад:

- `clear` / `copy_from` / `try_copy_from`: дубора навиштани муҳтаво аз ҳамон қитъаи хотира.
- `reserve_head` / `advance` / `unadvance`: илова ва хориҷ кардани сархатро дар ҷойи пайванд, бе кӯчондани бор.
- `prepare_for_rx` / `prepare_len`: пеш аз қабул дарозӣ ва фосилаи навиштанро омода кардан.

`LocalSlabPool::new(prealloc)` arena-ро пешакӣ ҷудо мекунад, `take` саҳифаи пешфарзро мегирад, `take_for(cap)` хурдтарин саҳифаеро мегирад, ки `cap`-ро ҷой медиҳад, `SlabPage` ҳангоми `Drop` фавран ба pool бармегардад ва `trim_idle_rss` ҳангоми бефоида будан саҳифаҳои физикиро ба система бармегардонад.

### Воситаҳои UDP ва TCP

`HioUdpLink` сокетти UDP-и баҳсшударо мепечонад ва `AsyncLink<SlabPage>`-ро татбиқ мекунад:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: як сокет ё pool-и портҳои пайдарпай.
- `bind_reuse_port`: барои worker-ҳои бисёрияда як портро муштарак кардан ва тақсимотро аз рӯи ҷараён ба ядро супоридан.
- Ҳангоми сохтан GSO ва `UDP_GRO`-и Linux-ро месанҷад; `with_mtu` MTU-и эълоншудаи роҳро иваз мекунад.
- `set_ttl` TTL-и IPv4 ё шумораи ҷаҳишҳои IPv6-ро муқаррар мекунад, `set_ecn` нишони ECN-и баромадаро иваз мекунад.

`TcpLink` ҷараёни боэътимоди чорчӯбабандишудаи `[u16_be дарозӣ | бор]`-ро пешниҳод мекунад, `LinkCaps::RELIABLE_STREAM`-ро эълон мекунад ва бо сархати 2-байтаи захирашуда ва `BytesMut`-и бе нусхабардорӣ такягоҳи қабулу фиристодани чорчӯбаҳоро фароҳам меорад (ҳамчунин `recv_frame_bytes_mut`-ро пешниҳод мекунад, ки чорчӯбаи `BytesMut`-и назоратшавандаро мустақиман мебурад). `connect` пайванд месозад, `connect_reuse` ва `sim_open_reuse` кушодани ҳамзамони TCP-ро дастгирӣ мекунанд, `TcpListener::bind` ва `accept` пайвандҳоро қабул мекунанд. `TcpError` ва `TcpResult` хатоҳоро ҷамъбаст мекунанд.

### `HioMpConn` ва `HioMpListener`

`HioMpConn` дастаи пайванди яксессия аст ва reactor-и поёнӣ то баста шудан фаъолияти худро идома медиҳад:

- `connect(link_li, peer_addr_li, cfg)`: муштарӣ занг мезанад ва роҳҳо мувофиқи ҷуфти `(link, peer_addr)` месозанд.
- `listen(link_li, cfg)`: хидматрасон дар пайванди аллакай пайвастшуда сессия месозад.
- `from_punched(role, path_li, cfg)`: `PunchedPath`-и ба дастомадаро мустақиман истифода бурдан ва мувофиқати як ба як байни тарафи маҳаллӣ ва дурро нигоҳ доштан.
- `handle()`: `&MpShardHandle`-ро барои worker-ҳои байни ядроҳо гирифтан.
- `local_addr_li()`: суроғаи пайванди поёнӣ.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: роҳҳоро ҳангоми кори сессия ба таври гарм илова кардан.
- `path_delivered_li()` / `path_rx_byte_li()`: байтҳои acked / RX-ро барои ҳар як роҳ ҷамъ кардан.
- `telemetry()`: дастаи хондани telemetry-ро бе нигоҳ доштани он гирифтан.
- `into_handle()`: дастаро истеъмол кардан ва `MpShardHandle`-ро барои интиқоли байниравандӣ гирифтан.

`HioMpListener::plan(addr, port_cnt, cfg)` нақшаи пайвастшавиро танҳо сабт мекунад; `accept` ҳангоми иҷро дар муҳити иҷрои hio портҳоро мепайвандад ва `HioMpConn<HioUdpLink>`-и хидматрасонро бармегардонад; `plan_addr_li` суроғаҳои муайяншударо такроран истифода мебарад.

### Дастаи муштараки сессия `MpSessionHandle`

`HioMpConn` ва `MuxSessionHandle` ҳар ду тавассути `Deref` `MpSessionHandle`-ро такроран истифода мебаранд; усулҳои ҷараён, паём, мувофиқа ва омориҳо танҳо як бор татбиқ мешаванд:

- `open_stream` / `send` / `recv`: ҷараёни боэътимод.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: паёми нобоэътимод.
- `close`: ба таври муносиб бастан.
- `wait_established` / `is_established`：интизорӣ ё санҷиши анҷоми дастдодан.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`：омор ва тасвири лаҳзавии роҳ.
- `handle()`：гирифтани `MpShardHandle`.

### `MpShardHandle`

Дастаи дорои ҳудуди байни корутинҳои байни-меҳварӣ ва reactor, ки `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, ирсол ва қабули паёмҳои датаграммӣ ва `close`-ро дастгирӣ мекунад. Он аз баровардани ҳолати муомилаи `Rc<RefCell<_>>` аз риштаи reactor пешгирӣ мекунад.

### `HioMpMux` ва `MuxSessionHandle`

`HioMpMux` мувофиқи идентификатори муомилаи нофаҳмо портҳои мусхаммаси UDP ва як порти гӯшакунандаи TCP-ро ба истифода мебарорад:

- `new(udp_li, tcp_listener_li)`：оғоз кардани мукраранҷомкунандаи якриштагӣ.
- `register(key, cfg)`：ба қайд гирифтани муомила бо `ObfsKey`, баргардонидани `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`：пайваст кардани воситаи саёҳат ё бозгашт ба муомилаи мавҷуда.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`：саволҳои сатҳи идорамандӣ.
- `send_punch`：фиристодани бастаи санҷишии нофаҳмои сӯрохзанӣ аз socket-и мусхаммаси UDP.
- `dial_mux_tcp`：ба порти гӯшакунандаи мусхаммаси TCP-и тарафи муқобил занг задан ва тасдиқи ҳувиатро ба анҷом расонидан.

`MuxSessionHandle` дастаи як муомилаест, ки дар дохили `HioMpMux` ба қайд гирифта шудааст:

- `session_id()`：рақами муомилаи ба қайд гирифташуда.
- `path_cnt()`：шумораи роҳҳои ҷорие, ки тавассути мукраранҷомкунанда ба қайд гирифта шудаанд.
- Усулҳои дигари ҷараён, датаграмма, дастдодан ва омор тавассути `Deref` `MpSessionHandle`-ро ба таври такрорӣ истифода мебаранд.

`mux_driver_cfg`, `mux_runtime_builder` ва `tcp_rx_cap` танзимоти тавсияшудаи тарафи серверро муайян мекунанд.

### Мизбони сӯрохзанӣ

`HioPunchHost` интерфейси `PunchHost`-и [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)-ро амалӣ месозад ва пайвасткунии UDP, захираи портҳо, кушодаи ҳамзамони TCP, хоб ва соатро фароҳам меорад, то стратегияҳои сӯрохзанӣ мустақиман дар socket-ҳои воқеӣ иҷро шаванд.

`ObfsPunchHost::new(key, dir_client)` болои он қабати [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)-ро мепӯшонад, то ҳамаи стратегияҳои сӯрохзанӣ дар пайвандҳои нофаҳмо ба таври шаффоф кор кунанд; `new_aead256` калиди самтдори AES-256-GCM-ро истифода мебарад.

### Crate-ҳои дахлдор

- [hio](https://atomgit.com/net3/hio)：муҳити иҷрои асинхронии поёнии асосишуда бар анҷом ва socket.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：машинаи ҳолатии протоколи бисёрроҳа.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：абстраксияи пайванд ва trait-и буферӣ.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)：пӯшидан ва заминаи AEAD.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：стратегияҳо ва ҳамоҳангсозии сӯрохзанӣ.

## Тафсилоти арзёбии иқтидори иҷро

${ ./bench/detail.md }
