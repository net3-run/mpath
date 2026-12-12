# hio нигезендәге күп юнәлешле тапшыру адаптация катламы

`mpath-hio` sans-I/O-ның [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) сеансын [hio](https://atomgit.com/net3/hio) эшләү мохитенә тоташтыра.

Бер reactor биреме сеанс халәтен саклый, берничә керү-чыгу биреме аскы бәйләнешләрне эшләтә, төрле потоктагы чакыручылар reactor белән чикләнгән фрагмент тоткарлары аша элемтәгә керә. Бу crate бары тик адаптацияне башкара: нуль күчерүле битлек пулы, UDP/TCP йөрткечләре, уртак порт мультиплексләү һәм туннель хосты; hio-ның эшләү мохитен һәм планлаштыручысын кабат тормышка ашырмый.

## Җитештерүчәнлек чагыштыруы

${ ./bench/overview.md }

## Куллану һәм интерфейслар

```rust
//! hio эшләү мохитендә ике бәйләнешле UDP күп юнәлешле сеансы төзеп, бер агымны тапшыру мисалы.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Сервер 0 портында ике UDP бәйләнеше бәйләй, accept чакырылганнан соң гына портны чынлап били.
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Клиент шул ук адреста ике бәйләнеш бәйләй һәм серверның чын адресы буенча симметрик ике юнәлеш төзи.
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Тәртипле югары тизлекле агым ачып, җибәргәннән соң язу юнәлешен FIN белән яба.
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
    println!("Алынган байтлар саны: {}", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Тулы кодны [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs) файлында карагыз.

### `SlabPage` һәм `LocalSlabPool`

`SlabPage` — потокка хас arena-дан алынган кабат кулланыла торган битлек; `SLAB_CAP` — 2 KiB. Ул `mpath_link::OwnedBuf` тормышка ашлый һәм баш өлешендәге курсор белән резервланган урынны теркәп бара:

- `clear` / `copy_from` / `try_copy_from`: бер үк хәтер өлкәсен кабат кулланып эчтәлекне яңадан яза.
- `reserve_head` / `advance` / `unadvance`: бәйләнештә йөкне күчермичә, баш өлешен урынында арттыра яки киметә.
- `prepare_for_rx` / `prepare_len`: кабул итү алдыннан озынлыкны һәм язарга мөмкин булган өлкәне әзерли.

`LocalSlabPool::new(prealloc)` arena-ны алдан бүлеп бирә, `take` — стандарт битлек ала, `take_for(cap)` — `cap` күләмен сыйдыра торган иң кечкенә битлекне ала; `SlabPage` `Drop` чакырылганда шунда ук пулга кайта, ә `trim_idle_rss` буш вакытта физик битлекләрне системага кире кайтара.

### UDP һәм TCP йөрткечләре

`HioUdpLink` көйләнгән UDP socket-ын уратып ала һәм `AsyncLink<SlabPage>` тормышка ашлый:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: бер socket яки эзлекле портлар пулы.
- `bind_reuse_port`: берничә ядродагы worker-ларга бер үк портны уртак куланырга мөмкинлек бирә; таратуны ядро агым буенча үзе башкара.
- Төзү вакытында GSO һәм Linux `UDP_GRO` хәлләре тикшерелә; `with_mtu` белдерелгән юнәлеш MTU-сын алыштыра.
- `set_ttl` IPv4 TTL-ын яки IPv6 сикерүләр санын билгели, `set_ecn` чыгыш ECN тамгаларын алыштыра.

`TcpLink` `[u16_be озынлык | йөк]` форматында кадрларга бүленгән ышанычлы агым тәкъдим итә, `LinkCaps::RELIABLE_STREAM` игълан итә һәм 2 байтлыклы резерв баш өлеше белән нуль күчерүле `BytesMut` буферы ярдәмендә кадрларны керү-чыгуны тәэмин итә (шулай ук контрольдә тотылган `BytesMut` кадрларын турыдан-туры чыгаручы `recv_frame_bytes_mut` тәкъдим ителә). `connect` бәйләнеш төзи, `connect_reuse` һәм `sim_open_reuse` TCP-ны берьюлы ачырга ярдәм итә, `TcpListener::bind` һәм `accept` тоташуларны кабул итә. `TcpError` һәм `TcpResult` хаталарны берләштерә.

### `HioMpConn` һәм `HioMpListener`

`HioMpConn` — бер сеанс өчен тоташу тоткары; аскы reactor ябылганчы эшләвен дәвам итә:

- `connect(link_li, peer_addr_li, cfg)`: клиент тоташуны башлый, юнәлешләр `(link, peer_addr)` парлары буенча төзелә.
- `listen(link_li, cfg)`: сервер инде бәйләнгән бәйләнештә сеанс төзи.
- `from_punched(role, path_li, cfg)`: туннельләү нәтиҗәсендә алынган `PunchedPath`-ны турыдан-туры куллана, локаль һәм ерак якларны бер-берсенә туры китереп саклый.
- `handle()`: төрле ядролардагы worker-лар өчен `&MpShardHandle` ала.
- `local_addr_li()`: аскы бәйләнеш бәйләнгән адрес.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: эшләп торган сеанска юнәлешләрне җылы өсти.
- `path_delivered_li()` / `path_rx_byte_li()`: һәр юнәлеш буенча ack-ланган / RX байтларын туплый.
- `telemetry()`: telemetry-ны үз кулына алмыйча укыу тоткасы кайтара.
- `into_handle()`: тотканы кулланып бетерә һәм `MpShardHandle`-ны алып, аны потоклар арасында күчерергә мөмкинлек бирә.

`HioMpListener::plan(addr, port_cnt, cfg)` бәйләү планын гына теркәп кала, ә `accept` чакырылганда hio эшләү мохите эчендә портларны бәйләп, сервер `HioMpConn<HioUdpLink>`-ын кайтара; `plan_addr_li` билгеләнгән адресны кабат куллана ала.

### Уртак сеанс тоткасы `MpSessionHandle`

`HioMpConn` һәм `MuxSessionHandle` икесе дә `Deref` аша `MpSessionHandle`-ны уртак куллана; агым, датаграмма, кул селтәү һәм статистика ысуллары бер тапкыр гына тормышка ашырыла:

- `open_stream` / `send` / `recv`: ышанычлы агым.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: ышанычсыз датаграмма.
- `close`: сеансны әдәпле рәвештә яба.
- `wait_established` / `is_established`：рысу тәмамлануын көтү яки тикшерү.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`：статистика һәм юл момент күренеше.
- `handle()`：`MpShardHandle` алу.

### `MpShardHandle`

Ядро аша корутиннар белән reactor арасындагы чикләнгән дескриптор; ул `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, датаграмма җибәрү-кабул итү һәм `close` эшләрен хуплый. Ул `Rc<RefCell<_>>` сеанс халәтен reactor потокиннан тышка чыгарудан саклый.

### `HioMpMux` һәм `MuxSessionHandle`

`HioMpMux` буталган сеанс ID буенча уртак UDP портын һәм бер TCP тыңлау портын кабат куллана:

- `new(udp_li, tcp_listener_li)`：бер потоклы мультиплексторны эшләтеп җибәрү.
- `register(key, cfg)`：`ObfsKey` ярдәмендә сеансны теркәү һәм `MuxSessionHandle` кайтару.
- `attach_udp_link` / `attach_tcp_link`：роуминг яки кире кайту ташыгычын гамәлдәге сеанска тоташтыру.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`：идарә өлкәсендәге сораштырулар.
- `send_punch`：уртак UDP socket аша буталган тишү тикшерү пакетын җибәрү.
- `dial_mux_tcp`：каршы якның уртак TCP тыңлау портына тоташу һәм аутентификацияне тәмамлау.

`MuxSessionHandle` — `HioMpMux` эчендә теркәлгән бер сеанс дескрипторы:

- `session_id()`：теркәлгән сеанс номерын алу.
- `path_cnt()`：мультиплекстор аша теркәлгән хәзерге юллар санын алу.
- Калган агым, датаграмма, рысу һәм статистика ысуллары `Deref` ярдәмендә `MpSessionHandle` ресурсларын кабат куллана.

`mux_driver_cfg`, `mux_runtime_builder` һәм `tcp_rx_cap` сервер өчен тәкъдим ителгән көйләүләрне бирә.

### Тишү хосты

`HioPunchHost` [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) проектының `PunchHost` интерфейсын тормышка ашыра; ул UDP бәйләнеше, портлар пулы, TCPне берьюлы ачу, йоклау һәм сәгать мөмкинлекләрен тәкъдим итә, шуңа тишү стратегияләре турыдан-туры чын socketларда эшли ала.

`ObfsPunchHost::new(key, dir_client)` аның өстенә тагын бер [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) катламын өсти һәм барлык тишү стратегияләренә буталган каналларда үтә күренмәле эшләргә мөмкинлек бирә; `new_aead256` юнәлешле AES-256-GCM ачкычын куллана.

### Бәйле crateлар

- [hio](https://atomgit.com/net3/hio)：төп дәрәҗәдәге асинхрон эшләү мохите һәм socketлар.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：күп юллы протокол халәт машинасы.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：канал абстракциясе һәм буферлау traitлары.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)：буталау һәм AEAD белән урату.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：тишү стратегияләре һәм координация.

## Җитештерүчәнлек бәяләүенең җентекле мәгълүматы

${ ./bench/detail.md }
