# Слој за адаптација на повеќепатемен пренос заснован врз hio

`mpath-hio` ги поврзува сесиите на sans-I/O [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) со runtime-от на [hio](https://atomgit.com/net3/hio).

Една reactor-задача го чува статусот на сесијата, додека неколку задачи за испраќање и примање ги управуваат долните врски; повикувачите меѓу нишки комуницираат со reactor-от преку ограничени дескриптори на фрагменти. Овој crate само ја врши адаптацијата: пул на страници без копирање, UDP/TCP-носачи, споделено мултиплексирање на порти и хост за пробивање; не го имплементира повторно runtime-от и распоредувањето на hio.

## Споредба на перформансите

${ ./bench/overview.md }

## Употреба и интерфејси

```rust
//! Демонстрација на воспоставување двоврска UDP повеќепатемена сесија во hio runtime и пренос на еден тек.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Серверот врзува две UDP-врски на портата 0 и ги зафаќа портите дури по accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Клиентот врзува две врски на истата адреса и воспоставува симетрични две патеки кон вистинската адреса на серверот
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Отвора уреден високоскоростен тек, го испраќа и веднаш го затвора правецот на пишување со FIN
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
    println!("Примени {} бајти", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Целосниот код е достапен во [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` и `LocalSlabPool`

`SlabPage` е реупотреблива страница од нишка-локален arena, а `SLAB_CAP` изнесува 2 KiB. Таа ја имплементира `mpath_link::OwnedBuf` и со курсор во заглавјето го бележи резервираниот простор:

- `clear` / `copy_from` / `try_copy_from`: ја преписува содржината во истата меморија при реупотреба.
- `reserve_head` / `advance` / `unadvance`: додава или отстранува заглавје на врската на самото место, без преместување на товарот.
- `prepare_for_rx` / `prepare_len`: го уредува должинскиот и пишувачкиот опсег пред приемот.

`LocalSlabPool::new(prealloc)` еднаш го алоцира arena; `take` зема стандардна страница, а `take_for(cap)` ја зема најмалата страница што може да го смести `cap`. `SlabPage` веднаш се враќа во пулот при `Drop`, а `trim_idle_rss` ги враќа физичките страници на системот кога се слободни.

### UDP- и TCP-носачи

`HioUdpLink` обвиткува оптимизиран UDP сокет и ја имплементира `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: еден сокет или пул на порти по редослед.
- `bind_reuse_port`: овозможува повеќе-јадрени worker-и да ја споделуваат истата порта, при што кернелот ги распределува потоците.
- При конструирање се детектираат GSO и Linux `UDP_GRO`; `with_mtu` го прекопијува објавениот патен MTU.
- `set_ttl` ја поставува IPv4 TTL или бројот на скокови кај IPv6, а `set_ecn` го менува ECN-ознакувањето при излегување.

`TcpLink` обезбедува сигурен тек со рамки од типот `[u16_be должина | товар]`, го објавува `LinkCaps::RELIABLE_STREAM` и преку 2-бајтно резервирано заглавје и нула-копирачки `BytesMut` ги приспособува баферите за рамкување при испраќање и примање (достапен е и `recv_frame_bytes_mut`, кој директно издвојува рамка од типот `BytesMut` со контролирана големина). `connect` воспоставува врска, а `connect_reuse` и `sim_open_reuse` овозможуваат истовремено отворање на TCP; `TcpListener::bind` и `accept` прифаќаат врски. `TcpError` и `TcpResult` ги обединуваат грешките.

### `HioMpConn` и `HioMpListener`

`HioMpConn` е дескриптор за врската на една сесија, а долниот reactor продолжува да работи сè до затворањето:

- `connect(link_li, peer_addr_li, cfg)`: клиентот се јавува, а патеките се воспоставуваат во парови според `(link, peer_addr)`.
- `listen(link_li, cfg)`: серверот создава сесија врз веќе врзаната врска.
- `from_punched(role, path_li, cfg)`: директно ги користи `PunchedPath` добиени преку пробивање, задржувајќи едно-на-едно соодветствување меѓу локалната и далечната страна.
- `handle()`: го добива `&MpShardHandle` за меѓу-јадрени worker-и.
- `local_addr_li()`: адресата на која е врзана долната врска.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: топли додавање на патеки во сесијата што работи.
- `path_delivered_li()` / `path_rx_byte_li()`: ги собираат вкупно acked / RX бајти по патека.
- `telemetry()`: дескриптор за читање на телеметријата без задржување.
- `into_handle()`: го троши дескрипторот и го извлекува `MpShardHandle` за пренос меѓу нишки.

`HioMpListener::plan(addr, port_cnt, cfg)` само го бележи планот за врзување; `accept` ги врзува портите во hio runtime-от и враќа серверски `HioMpConn<HioUdpLink>`; `plan_addr_li` може повторно да ја користи наведената адреса.

### Споделен дескриптор на сесијата `MpSessionHandle`

`HioMpConn` и `MuxSessionHandle` преку `Deref` го реупотребуваат `MpSessionHandle`, па методите за текови, податоци, ракување и статистика се имплементирани само еднаш:

- `open_stream` / `send` / `recv`: сигурен тек.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: несигурни податоци.
- `close`: елегантно затворање.
- `wait_established` / `is_established`: очекување или проверка за завршување на рачкањето.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: статистика и снимка на патеката.
- `handle()`: добивање на `MpShardHandle`.

### `MpShardHandle`

Ограничен хендлер меѓу меѓујадрените корутини и reactor, со поддршка за `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, испраќање и примање датаграми и `close`. Тој спречува изнесување на сесијата `Rc<RefCell<_>>` надвор од нишката на reactor.

### `HioMpMux` и `MuxSessionHandle`

`HioMpMux` ги поврзува споделената UDP-порта и една TCP-порта за слушање според заматениот ID на сесијата:

- `new(udp_li, tcp_listener_li)`: активирање на едноништен мултиплексер.
- `register(key, cfg)`: регистрирање сесија со `ObfsKey`, враќа `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: прикачување на роаминг или резервен носител кон постојна сесија.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: прегледи преку управувачкиот интерфејс.
- `send_punch`: испраќање заматен пакет за пробување преку споделениот UDP-сокет.
- `dial_mux_tcp`: поврзување кон споделената TCP-порта за слушање на спротивната страна и завршување на автентикацијата.

`MuxSessionHandle` е хендлер за една сесија регистриран во `HioMpMux`:

- `session_id()`: број на регистрираната сесија.
- `path_cnt()`: тековен број на патеки регистрирани преку мултиплексерот.
- Преостанатите методи за проток, датаграми, рачкање и статистика се поврзуваат кон `MpSessionHandle` преку `Deref`.

`mux_driver_cfg`, `mux_runtime_builder` и `tcp_rx_cap` даваат препорачани конфигурации за серверот.

### Домаќин за пробување

`HioPunchHost` го имплементира `PunchHost` од [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), обезбедувајќи UDP-врзување, пул од порти, истовремено отворање на TCP, спиење и часовник, така што стратегиите за пробување можат директно да се извршуваат врз вистински сокекти.

`ObfsPunchHost::new(key, dir_client)` дополнително обвиткува слој од [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs), овозможувајќи сите стратегии за пробување транспарентно да работат врз заматени врски; `new_aead256` користи насокни AES-256-GCM клучеви.

### Поврзани crate-а

- [hio](https://atomgit.com/net3/hio): асинхрон runtime и сокекти на ниско ниво засновани на завршувања.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): машина со состојби за протоколот со повеќе патеки.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): апстракција на врски и trait за баферирање.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): заматување и AEAD-обвиткување.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): стратегии и координација за пробување.

## Детали за оцената на перформансите

${ ./bench/detail.md }
