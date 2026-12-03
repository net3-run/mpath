# Адаптивен слой за многопътен транспорт, базиран на hio

`mpath-hio` свързва сесиите на sans-I/O [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) с изпълнителната среда на [hio](https://atomgit.com/net3/hio).

Една задача на реактора държи състоянието на сесията, няколко задачи за изпращане и приемане управляват основните връзки, а повикващите от други нишки комуникират с реактора чрез ограничен опис на фрагмент. Този crate извършва само адаптация: пул от страници с нулево копиране, UDP/TCP носещи, мултиплексиране на споделени портове и хост за пробиване — не реализира повторно изпълнителната среда и планирането на hio.

## Сравнение на производителността

${ ./bench/overview.md }

## Използване и интерфейс

```rust
//! Демо: създаване на многопътна UDP сесия с две връзки в изпълнителната среда на hio и предаване на един поток.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Сървърът свързва две UDP връзки на порт 0; портовете се заемат реално едва след accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Клиентът свързва две връзки към една и съща адрес и създава два симетрични пътя към действителния адрес на сървъра
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Отваря един подреден високоскоростен поток, изпраща и незабавно затваря писателската посока с FIN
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
    println!("Получени {} байта", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Пълният код се намира в [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` и `LocalSlabPool`

`SlabPage` е повторно използвана страница от нишко-локална arena, `SLAB_CAP` е 2 KiB. Реализира `mpath_link::OwnedBuf` и използва заглавен курсор за отбелязване на резервирано пространство:

- `clear` / `copy_from` / `try_copy_from`: повторно използване на същия блок памет за преписване на съдържанието.
- `reserve_head` / `advance` / `unadvance`: добавяне и премахване на заглавка на място върху връзката, без преместване на полезния товар.
- `prepare_for_rx` / `prepare_len`: подреждане на дължината и записваемия интервал преди приемане.

`LocalSlabPool::new(prealloc)` предварително отделя arena, `take` взима страницата по подразбиране, `take_for(cap)` взима най-малката страница, която побира `cap`, `SlabPage` се връща веднага в пула при `Drop`, а `trim_idle_rss` при бездействие връща свободните физически страници на системата.

### UDP и TCP носещи

`HioUdpLink` опакова оптимизиран UDP сокет и реализира `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: единичен сокет или пореден пул от портове.
- `bind_reuse_port`: споделен порт за многоядрови работници, разпределяне по потоци от ядрото.
- При инициализация се откриват GSO и Linux `UDP_GRO`; `with_mtu` заобикаля обявената пътечна MTU.
- `set_ttl` задава IPv4 TTL или брой скокове за IPv6, `set_ecn` превключва изходящата ECN маркировка.

`TcpLink` осигурява надежден поток с кадриране `[u16_be дължина | натоварване]`, декларира `LinkCaps::RELIABLE_STREAM` и чрез 2-байтен запазен заглавен ред и `hio::buf::ByteBufMut` поддържа zero-copy кадриране за изпращане и приемане (също така предлага `recv_frame_bytes_mut`, който директно изрязва контролируем `BytesMut` кадър). `connect` изгражда връзката, `connect_reuse` и `sim_open_reuse` поддържат едновременно отваряне на TCP, а `TcpListener::bind` и `accept` приемат връзки. `TcpError` и `TcpResult` агрегират грешките.

### `HioMpConn` и `HioMpListener`

`HioMpConn` е опис на връзка за една сесия; задният реактор продължава да работи до затваряне:

- `connect(link_li, peer_addr_li, cfg)`: клиентско събиране, пътите се създават по двойки `(link, peer_addr)`.
- `listen(link_li, cfg)`: сървърът създава сесия върху вече свързана връзка.
- `from_punched(role, path_li, cfg)`: директно използване на `PunchedPath`, получен при пробиване, с еднозначно съответствие между локалния и отдалечения край.
- `handle()`: получаване на `&MpShardHandle` за межукерен работник.
- `local_addr_li()`: адрес на свързване на основната връзка.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: горещо добавяне на пътя към активна сесия.
- `path_delivered_li()` / `path_rx_byte_li()`: натрупан брой потвърдени / приети байти по всяка пътека.
- `telemetry()`: нездържащ опис за четене на телеметрията.
- `into_handle()`: потребяване на опис, взема `MpShardHandle` за преместване между нишки.

`HioMpListener::plan(addr, port_cnt, cfg)` само записва плана за свързване; при `accept` портовете се свързват вътре в изпълнителната среда на hio и се връща сървърен `HioMpConn<HioUdpLink>`; `plan_addr_li` позволява повторно използване на зададен адрес.

### Споделен опис на сесия `MpSessionHandle`

`HioMpConn` и `MuxSessionHandle` и двата чрез `Deref` повторно използват `MpSessionHandle`, като методите за потоци, датаграми, ръкостискане и статистика се реализират само веднъж:

- `open_stream` / `send` / `recv`: надежден поток.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: ненадеждни датаграми.
- `close`: плавно затваряне.
- `wait_established` / `is_established`: изчакване или проверка за завършено ръкостискане.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: статистика и снимки на пътеки.
- `handle()`: получаване на `MpShardHandle`.

### `MpShardHandle`

Ограничен опис между межукерни корутини и реактор, поддържащ `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, изпращане/приемане на датаграми и `close`. Той предотвратява износването на състоянието на сесията `Rc<RefCell<_>>` извън нишката на реактора.

### `HioMpMux` и `MuxSessionHandle`

`HioMpMux` повторно използва споделен UDP порт и един TCP порт за слушане според ID на заслонена сесия:

- `new(udp_li, tcp_listener_li)`: стартиране на еднонишков мултиплексор.
- `register(key, cfg)`: регистрация на сесия с `ObfsKey`, връща `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: приключване на роуминг или резервен носител към съществуваща сесия.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: запитвания на управленското ниво.
- `send_punch`: изпращане на заслонен пакет за пробиване от споделения UDP сокет.
- `dial_mux_tcp`: събиране към споделения TCP порт за слушане на отсрещната страна и завършване на автентикацията.

`MuxSessionHandle` е опис на регистрирана едносесийна връзка вътре в `HioMpMux`:

- `session_id()`: номер на регистрираната сесия.
- `path_cnt()`: брой на текущите пътища, регистрирани през мултиплексора.
- Останалите методи за потоци, датаграми, ръкостискане и статистика се повторно използват чрез `Deref` на `MpSessionHandle`.

`mux_driver_cfg`, `mux_runtime_builder` и `tcp_rx_cap` задават препоръчителна конфигурация за сървъра.

### Хост за пробиване

`HioPunchHost` реализира `PunchHost` от [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), осигурявайки UDP свързване, пул от портове, едновременно TCP отваряне, сън и часовник, което позволява стратегиите за пробиване да се изпълняват директно върху реални сокове.

`ObfsPunchHost::new(key, dir_client)` добавя допълнителен слой [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) върху него, като всички стратегии за пробиване работят прозрачно върху заслонени връзки; `new_aead256` използва насочен AES-256-GCM ключ.

### Свързани crate

- [hio](https://atomgit.com/net3/hio): основна приключваща асинхронна изпълнителна среда и сокове.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): многопътен протоколен автомат на състояния.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): абстракция на връзката и трейт за буфери.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): заслоняване и AEAD опаковане.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): стратегии за пробиване и координация.

## Детайли по оценката на производителността

${ ./bench/detail.md }
