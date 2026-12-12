# Многопутевой транспортный адаптивный слой на основе hio

`mpath-hio` подключает сессии sans-I/O [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) к рантайму [hio](https://atomgit.com/net3/hio).

Задача реактора хранит состояние сессии, несколько задач отправки/приёма управляют нижележащими каналами, а межпотоковые вызывающие стороны общаются с реактором через ограниченный фрагментированный дескриптор. Данный crate выполняет лишь адаптацию: пул страниц без копирования, UDP/TCP-носители, мультиплексирование общего порта и хост для пробивки; рантайм и планировщик hio не реализуются повторно.

## Сравнение производительности

${ ./bench/overview.md }

## Использование и интерфейс

```rust
//! Демонстрация создания двухканальной UDP-многопутевой сессии в рантайме hio и передачи одного потока.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Сервер привязывает два UDP-канала на порту 0; фактическая оккупация порта происходит только после accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Клиент привязывает два канала на том же адресе и формирует два симметричных пути по фактическим адресам сервера
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Открыть упорядоченный высокоскоростной поток, сразу после отправки закрыть направление записи с FIN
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
    println!("Получено {} байт", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Полный код см. в [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` и `LocalSlabPool`

`SlabPage` — переиспользуемая страница из локального потока arena, `SLAB_CAP` составляет 2 КиБ. Она реализует `mpath_link::OwnedBuf` и использует головной указатель для записи зарезервированного пространства:

- `clear` / `copy_from` / `try_copy_from`: переиспользование того же блока памяти для перезаписи содержимого.
- `reserve_head` / `advance` / `unadvance`: добавление и удаление заголовка на месте на канале, без перемещения полезной нагрузки.
- `prepare_for_rx` / `prepare_len`: приведение длины и записываемого диапазона в порядок перед приёмом.

`LocalSlabPool::new(prealloc)` предварительно выделяет арену, `take` берёт страницу по умолчанию, `take_for(cap)` берёт минимальную страницу, вмещающую `cap`, `SlabPage` немедленно возвращается в пул при `Drop`, `trim_idle_rss` при простое возвращает физические страницы системе.

### UDP и TCP-носители

`HioUdpLink` инкапсулирует настроенный UDP-сокет и реализует `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: один сокет или последовательный пул портов.
- `bind_reuse_port`: общий порт для многопоточных worker, диспетчеризация потоков передаётся ядру.
- При создании обнаруживаются GSO и Linux `UDP_GRO`; `with_mtu` переопределяет объявленный MTU пути。
- `set_ttl` устанавливает TTL IPv4 или число хопов IPv6, `set_ecn` переключает исходящие метки ECN.

`TcpLink` предоставляет надёжный поток с кадрированием `[u16_be длина | payload]`, декларирует `LinkCaps::RELIABLE_STREAM` и поддерживает кадрированную передачу и приём через 2-байтный зарезервированный заголовок и адаптированный буфер с нулевой копией на `BytesMut` (также предоставляется `recv_frame_bytes_mut` для прямого выделения управляемого кадра `BytesMut`). `connect` устанавливает соединение, `connect_reuse` и `sim_open_reuse` поддерживают одновременное открытие TCP, `TcpListener::bind` и `accept` принимают входящие соединения. `TcpError` и `TcpResult` аккумулируют ошибки.

### `HioMpConn` и `HioMpListener`

`HioMpConn` — дескриптор соединения для одной сессии; нижележащий реактор продолжает работу до закрытия:

- `connect(link_li, peer_addr_li, cfg)`: клиентский дозвон; пути формируются парами по `(link, peer_addr)`.
- `listen(link_li, cfg)`: серверная сторона создаёт сессию на уже привязанном канале.
- `from_punched(role, path_li, cfg)`: непосредственное использование `PunchedPath`, полученного пробивкой, с сохранением попарного соответствия локальной и удалённой сторон.
- `handle()`: получить `&MpShardHandle` для межъядерных worker.
- `local_addr_li()`: адрес привязки нижележащего канала.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: динамическое добавление путей в работающую сессию.
- `path_delivered_li()` / `path_rx_byte_li()`: накопительный подсчёт подтверждённых / принятых байтов по каждому пути.
- `telemetry()`: не владеющий дескриптор чтения telemetry.
- `into_handle()`: потребление дескриптора, извлечение `MpShardHandle` для перемещения между потоками.

`HioMpListener::plan(addr, port_cnt, cfg)` лишь фиксирует план привязки; при `accept` порты привязываются внутри рантайма hio и возвращается серверный `HioMpConn<HioUdpLink>`; `plan_addr_li` позволяет переиспользовать заданный адрес.

### Общий дескриптор сессии `MpSessionHandle`

`HioMpConn` и `MuxSessionHandle` оба через `Deref` переиспользуют `MpSessionHandle`, при этом методы потоков, датаграмм, рукопожатия и статистики реализуются единожды:

- `open_stream` / `send` / `recv`: надёжные потоки.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: ненадёжные датаграммы.
- `close`: изящное закрытие.
- `wait_established` / `is_established`: ожидание или проверка завершения рукопожатия.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: статистика и снимок состояния путей.
- `handle()`: получить `MpShardHandle`.

### `MpShardHandle`

Ограниченный дескриптор между межъядерными корутинами и реактором, поддерживающий `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, отправку и приём датаграмм, а также `close`. Исключает вынос состояния сессии `Rc<RefCell<_>>` из потока реактора.

### `HioMpMux` и `MuxSessionHandle`

`HioMpMux` переиспользует общий UDP-порт и TCP-порт прослушивания по идентификатору зашифрованной сессии:

- `new(udp_li, tcp_listener_li)`: запуск однопоточного мультиплексора.
- `register(key, cfg)`: регистрация сессии по `ObfsKey`, возвращает `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: подключение бестушевого или резервного носителя к существующей сессии.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: запросы управлению.
- `send_punch`: отправка зашифрованного пакета-зонда для пробивки из общего UDP-сокета.
- `dial_mux_tcp`: дозвон на общий TCP-порт прослушивания противника и завершение аутентификации.

`MuxSessionHandle` — дескриптор одиночной сессии, зарегистрированной в `HioMpMux`:

- `session_id()`: номер зарегистрированной сессии.
- `path_cnt()`: текущее число путей, зарегистрированных через мультиплексор.
- Остальные методы потоков, датаграмм, рукопожатия и статистики переиспользуют `MpSessionHandle` через `Deref`.

`mux_driver_cfg`, `mux_runtime_builder` и `tcp_rx_cap` задают рекомендуемые конфигурации серверной стороны.

### Хост для пробивки

`HioPunchHost` реализует `PunchHost` из [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), предоставляя UDP-привязку, пул портов, одновременное открытие TCP, сон и часы, что позволяет запускам пробивки работать непосредственно на реальных сокетах.

`ObfsPunchHost::new(key, dir_client)` накладывает дополнительный слой [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs), обеспечивая прозрачную работу всех стратегий пробивки на зашифрованных каналах; `new_aead256` использует направленный ключ AES-256-GCM.

### Связанные crate

- [hio](https://atomgit.com/net3/hio): нижележащий completion-based асинхронный рантайм и сокеты.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): конечный автомат многопутевого протокола.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): абстракция канала и трейт буферизации.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): обфускация и AEAD-инкапсуляция.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): стратегии и координация пробивки.

## Детали оценки производительности

${ ./bench/detail.md }
