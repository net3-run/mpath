# hio негізіндегі көп жолды берілім бейімдеу қабаты

`mpath-hio` sans-I/O [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) сессияларын [hio](https://atomgit.com/net3/hio) runtime-іне қосады.

Бір reactor тапсырмасы сессия күйін сақтайды, бірнеше қабылдау-жіберу тапсырмалары төмендегі желілерді басқарады, қос-тредті шақырушылар шектендірілген бөлік түрігі арқылы reactor-мен хабарласады. Бұл crate тек бейімдеуді істейді: нөлдік көшіру бет қоры, UDP/TCP тасымалдағыштар, ортақ порт мультиплексиясы және тесу қожайыны; hio runtime-і мен жоспарлауды қайталап іске асырмайды.

## Өнімділік салыстыруы

${ ./bench/overview.md }

## Қолдану және интерфейс

```rust
//! hio runtime-інде екі желілі UDP көп жолды сессиясын құрып, бір ағым жіберуді көрсетеді.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Сервер екі UDP желісін 0 портына байлайды, accept соң ғана нақты портты иемдейді
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Клиент бір мекенде екі желіні байлайды, сервердің нақты мекенімен симметриялы екі жол құрады
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Реттелген жоғары жылдамдықты ағым ашып, жіберген соң бірден FIN арқылы жазба бағытын жабады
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
    println!("{} байт қабылданды", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Толық кодты [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs) файлдарында табуға болады.

### `SlabPage` мен `LocalSlabPool`

`SlabPage` — тредке жергілікті аренадан алынатын қайта пайдалануға арналған бет, `SLAB_CAP` — 2 КиБ. Ол `mpath_link::OwnedBuf`-ті іске асырады және бастапқы курсор арқылы қосымша орынды жазып алады:

- `clear` / `copy_from` / `try_copy_from`: сол жады аймағын қайта пайдаланып мазмұнды жаңартады.
- `reserve_head` / `advance` / `unadvance`: желіде орында бас қосып, бас алып тастайды, жүкті көшірмейді.
- `prepare_for_rx` / `prepare_len`: қабылдау алдында ұзындық пен жазу аралығын реттейді.

`LocalSlabPool::new(prealloc)` arena-ны алдын ала бөледі, `take` әдепкі бетті алады, `take_for(cap)` `cap`-ты сыйатын ең кіші бетті алады, `SlabPage` `Drop` орындалғанда бірден қорға қайтарылады, `trim_idle_rss` бос тұрғанда физикалық беттерді жүйеге қайтарады.

### UDP мен TCP тасымалдағыштары

`HioUdpLink` реттелген UDP сокетін орап, `AsyncLink<SlabPage>`-ті іске асырады:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: бір сокет немесе ретпен порт қоры.
- `bind_reuse_port`: көп ядролы worker-лар бір портты ортақтасу үшін, ядро ағын бойынша таратады.
- Конструция кезінде GSO мен Linux `UDP_GRO` анықталады; `with_mtu` хабарланған жол MTU-ін басқарады.
- `set_ttl` IPv4 TTL немесе IPv6 секісу санын орнатады, `set_ecn` шығатын ECN белгісін ауыстырады.

`TcpLink` `[u16_be ұзындық | жүктеме]` кадрлау арқылы сенімді ағын ұсынады, `LinkCaps::RELIABLE_STREAM` декларациялайды және 2 байтлық резервтелген басыпана мен `hio::buf::ByteBufMut` арқылы нөлдік көшірулі кадрлау жіберу/қабылдауды қолдайды (қосымша `recv_frame_bytes_mut` басқарылатын `BytesMut` кадрды тікелей бөліп алу мүмкіндігін ұсынады). `connect` тізбекті құрады, `connect_reuse` және `sim_open_reuse` TCP бір мезетте ашуды қолдайды, `TcpListener::bind` және `accept` қосылуларды қабылдайды. `TcpError` және `TcpResult` қателерді жинақтайды.

### `HioMpConn` мен `HioMpListener`

`HioMpConn` — бір сессия қосылым түрігі, төмендегі reactor жабылғанша жұмыс істей береді:

- `connect(link_li, peer_addr_li, cfg)`: клиент нөмірлейді, жолдар `(link, peer_addr)` жұптарымен құрылады.
- `listen(link_li, cfg)`: сервер байланған желіде сессия құрады.
- `from_punched(role, path_li, cfg)`: тесу арқылы алынған `PunchedPath`-ті тікелей қолданады, жергілікті мен қашықтағы сәйкестікті сақтайды.
- `handle()`: ядралар арасындағы worker-інің `&MpShardHandle` түрігін алады.
- `local_addr_li()`: төмендегі желінің байланыс мекені.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: іске қосылған сессияға қызметте жол қосады.
- `path_delivered_li()` / `path_rx_byte_li()`: жол бойынша acked / RX байттарды жинайды.
- `telemetry()`: иеленбейтін telemetry оқу түрігі.
- `into_handle()`: түрікті сарптайды, `MpShardHandle`-ді тредтер арасында көшіру үшін алып кетеді.

`HioMpListener::plan(addr, port_cnt, cfg)` тек байланыс жоспарын жазып алады, `accept` кезінде hio runtime-інде порты байлап, серверлік `HioMpConn<HioUdpLink>` қайтарады; `plan_addr_li` белгіленген мекенді қайта пайдалана алады.

### Ортақ сессия түрігі `MpSessionHandle`

`HioMpConn` мен `MuxSessionHandle` екеуі де `Deref` арқылы `MpSessionHandle`-ді қайта пайдаланады, ағым, дерекпакет, қол алысу және статистика әдістері тек бір рет іске асырылады:

- `open_stream` / `send` / `recv`: сенімді ағым.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: сенімсіз дерекпакеттер.
- `close`: жұмсақ жабу.
- `wait_established` / `is_established`: қол алысу аяқталуын күту немесе сұрау.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: статистика мен жол сәулесі.
- `handle()`: `MpShardHandle`-ді алу.

### `MpShardHandle`

Ядралар арасындағы coroutine-мен reactor арасындағы шектендірілген түрік, `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, дерекпакет жіберу мен қабылдау және `close` қолдайды. Ол `Rc<RefCell<_>>` сессия күйін reactor тредінен шығаруды болдырмайды.

### `HioMpMux` мен `MuxSessionHandle`

`HioMpMux` бұзылған сессия ID бойынша ортақ UDP портын және бір TCP тыңдау портын қайта пайдаланады:

- `new(udp_li, tcp_listener_li)`: бір тредті мультиплексорды іске қосады.
- `register(key, cfg)`: `ObfsKey` бойынша сессияны тіркейді, `MuxSessionHandle` қайтарады.
- `attach_udp_link` / `attach_tcp_link`: көшу немесе қайтару тасымалдағыштарын бар сессияға жалғайды.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: басқару деңгейі сұраныстары.
- `send_punch`: ортақ UDP сокеттен бұзылған тесу зерттеу пакетін жібереді.
- `dial_mux_tcp`: қарсы жақ ортақ TCP тыңдау портына нөмірлеп, аутентификацияны аяқтайды.

`MuxSessionHandle` — `HioMpMux` ішінде тіркелген бір сессия түрігі:

- `session_id()`: тіркелген сессия нөмірі.
- `path_cnt()`: мультиплексор арқылы тіркелген қазіргі жол саны.
- Қалған ағым, дерекпакет, қол алысу және статистика әдістері `Deref` арқылы `MpSessionHandle`-ді қайта пайдаланады.

`mux_driver_cfg`, `mux_runtime_builder` және `tcp_rx_cap` серверлік ұсынылған конфигурацияны береді.

### Тесу қожайыны

`HioPunchHost` [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) `PunchHost`-ін іске асырады, UDP байлау, порт қоры, TCP бір мезгілде ашу, ұйқы және сағат қамтамасыз етеді, тесу стратегиясы нақты сокеттерде тікелей іске қосылатын болсын.

`ObfsPunchHost::new(key, dir_client)` одан тыс [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) қабатын орайды, барлық тесу стратегиясы бұзылған желіде анық жұмыс істесін; `new_aead256` бағытты AES-256-GCM кілті қолданады.

### Өзекті crate-тер

- [hio](https://atomgit.com/net3/hio): төменгі деңгейлі аяқталған асинхронды runtime және сокеттер.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): көп жолды протокол күй машинасы.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): желі абстракциясы және буфер trait-тері.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): бұзылған канал және AEAD орау.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): тесу стратегиясы мен үйлестіру.

## Өнімділік бағалау толық анықтамасы

${ ./bench/detail.md }
