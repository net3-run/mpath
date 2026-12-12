# Адаптаційний шар мультишляхової передачі на базі hio

`mpath-hio` під'єднує сесії sans-I/O [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) до рантайму [hio](https://atomgit.com/net3/hio).

Завдання реактора тримає стан сесії, кілька завдань передачі/прийому керують нижчорівневими ланками, виклики з інших потоків спілкуються з реактором через обмежений шматковий дескриптор. Цей crate лише адаптує: пул сторінок без копіювання, UDP/TCP-носії, мультиплексування спільного порту та вузол пробивання, не дублюючи реалізацію рантайму і планування hio.

## Порівняння продуктивності

${ ./bench/overview.md }

## Використання та інтерфейси

```rust
//! Приклад: створення сесії з подвійним UDP-каналом у мультишляховому режимі на рантаймі hio та передача одного потоку.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Сервер зв'язує два UDP-канали на порту 0, фактичне резервування порту відбувається лише після accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Клієнт зв'язує два канали за тією самою адресою та утворює симетричні два шляхи за фактичною адресою сервера
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Відкриває упорядкований високошвидкісний потік, після надсилання негайно закриває напрям запису із FIN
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
    println!("Отримано {} байтів", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Повний код — див. [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` та `LocalSlabPool`

`SlabPage` — переисковий блок сторінки з локальної для потоку арени, `SLAB_CAP` дорівнює 2 КіБ. Реалізує `mpath_link::OwnedBuf` та використовує курсор у заголовку для фіксації зарезервованого простору:

- `clear` / `copy_from` / `try_copy_from`: переисновий запис вмісту в той самий блок пам'яті.
- `reserve_head` / `advance` / `unadvance`: додавання і зняття заголовка на місці на ланці без переміщення вантажу.
- `prepare_for_rx` / `prepare_len`: узгодження довжини та записувального інтервалу перед прийомом.

`LocalSlabPool::new(prealloc)` передзадовляє arena, `take` повертає сторінку за замовчуванням, `take_for(cap)` повертає найменшу сторінку, що вміщує `cap`, `SlabPage` негайно повертається в пул при `Drop`, `trim_idle_rss` у стані простою повертає фізичні сторінки системі.

### UDP- та TCP-носії

`HioUdpLink` — обгортка над налагодженим UDP-сокетом, реалізує `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: одиночний сокет або послідовний пул портів.
- `bind_reuse_port`: спільний порт для багатоядерних воркерів, розподіл за потоками здійснює ядро.
- Під час конструювання виявляє GSO та `UDP_GRO` у Linux; `with_mtu` перевизначає оповіщений MTU шляху.
- `set_ttl` встановлює TTL для IPv4 або кількість хопів для IPv6, `set_ecn` перемикає позначку вихідного ECN.

`TcpLink` забезпечує надійний потік із розбиттям на кадри у форматі `[u16_be довжина | корисне навантаження]`, заявляє `LinkCaps::RELIABLE_STREAM` і за допомогою 2-байтового зарезервованого заголовка та адаптації через `BytesMut` із нульовим копіюванням підтримує буферизацію для відправки й отримання кадрів (окремо надається `recv_frame_bytes_mut`, який безпосередньо виділяє контрольований кадр у вигляді `BytesMut`). `connect` встановлює з’єднання, `connect_reuse` і `sim_open_reuse` підтримують одночасне відкриття TCP, а `TcpListener::bind` і `accept` приймають підключення. `TcpError` і `TcpResult` узагальнюють помилки.

### `HioMpConn` та `HioMpListener`

`HioMpConn` — дескриптор з'єднання окремої сесії, фоновий реактор працює до закриття:

- `connect(link_li, peer_addr_li, cfg)`: клієнтський діал, шляхи утворюються парами за `(link, peer_addr)`.
- `listen(link_li, cfg)`: сервер створює сесію на вже зв'язаній ланці.
- `from_punched(role, path_li, cfg)`: безпосереднє використання `PunchedPath`, отриманого пробиванням, збереження взаємної відповідності локального та віддаленого кінців.
- `handle()`: отримати `&MpShardHandle` для між'ядерного воркера.
- `local_addr_li()`: адреса зв'язування нижчорівневої ланки.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: гаряче додавання шляхів до активної сесії.
- `path_delivered_li()` / `path_rx_byte_li()`: накопичувальні acked / RX-байти по кожному шляху.
- `telemetry()`: непідтримуючий дескриптор читання телеметрії.
- `into_handle()`: споживає дескриптор, повертає `MpShardHandle` для переміщення між потоками.

`HioMpListener::plan(addr, port_cnt, cfg)` лише фіксує план зв'язування, під час `accept` порт резервується в межах рантайму hio та повертається серверний `HioMpConn<HioUdpLink>`; `plan_addr_li` дозволяє повторно використати вказану адресу.

### Спільний дескриптор сесії `MpSessionHandle`

`HioMpConn` і `MuxSessionHandle` обидва через `Deref` переисковують `MpSessionHandle`, методи потоків, датаграм, обміну ключами та статистики реалізовані лише один раз:

- `open_stream` / `send` / `recv`: надійний потік.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: ненадійні датаграми.
- `close`: коректне закриття.
- `wait_established` / `is_established`: очікування або запит завершення обміну ключами.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: статистика та миттєвий знімок шляхів.
- `handle()`: отримати `MpShardHandle`.

### `MpShardHandle`

Обмежений дескриптор між коRoutine на різних ядрах та реактором, підтримує `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, передачу/прийом датаграм та `close`. Уникає виведення стану сесії `Rc<RefCell<_>>` з потоку реактора.

### `HioMpMux` та `MuxSessionHandle`

`HioMpMux` переисковує спільний UDP-порт та один TCP-порт прослуховування за ID замішаної сесії:

- `new(udp_li, tcp_listener_li)`: запуск однопоточного мультиплексора.
- `register(key, cfg)`: реєстрація сесії за `ObfsKey`, повертає `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: підключення роумінгового або резервного носія до наявної сесії.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: запити управлінського шару.
- `send_punch`: надсилає замішаний пакет зондування пробивання зі спільного UDP-сокета.
- `dial_mux_tcp`: діал на спільний TCP-порт прослуховування на протилежному кінці та виконання аутентифікації.

`MuxSessionHandle` — дескриптор окремої сесії, зареєстрованої в межах `HioMpMux`:

- `session_id()`: номер зареєстрованої сесії.
- `path_cnt()`: поточна кількість шляхів, зареєстрованих через мультиплексор.
- Решта методів потоків, датаграм, обміну ключами та статистики переисковуються через `Deref` з `MpSessionHandle`.

`mux_driver_cfg`, `mux_runtime_builder` та `tcp_rx_cap` задають рекомендовану конфігурацію сервера.

### Вузол пробивання

`HioPunchHost` реалізує `PunchHost` з [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), надає зв'язування UDP, пул портів, одночасне відкриття TCP, сон та годинник, що дозволяє виконувати стратегії пробивання безпосередньо на реальних сокетах.

`ObfsPunchHost::new(key, dir_client)` додатково обгортає [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs), щоб усі стратегії пробивання прозоро працювали на замішаних ланках; `new_aead256` використовує спрямований ключ AES-256-GCM.

### Пов'язані crate

- [hio](https://atomgit.com/net3/hio): нижчорівневий event-driven асинхронний рантайм та сокети.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): автомат станів мультишляхового протоколу.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): абстракція ланки та трейти буферизації.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): замішування та AEAD-обгортка.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): стратегії та координація пробивання.

## Деталі оцінки продуктивності

${ ./bench/detail.md }
