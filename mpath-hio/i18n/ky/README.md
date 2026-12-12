# hio негизиндеги көп жолдук транспорт адаптация катмары

`mpath-hio` sans-I/O [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) сессияларын [hio](https://atomgit.com/net3/hio) runtime'га тутат.

Бир реактор иши сессия абалын карманат, бир нече жөнөтүү/кабыл алуу иштери негизги тутумду башкарат, башка потоктогу чалуучулар чектелген фрагмент колдору аркылуу реактор менен байланышат. Бул crate адаптация гана: нөл-копия бет пулу, UDP/TCP ташуучулары, орток порт мультиплекстери жана пичинг мезбону; hio runtime жана диспетчерин кайра жасоого баш ийбейт.

## Өнөр жөмдүүлүк салыштыруусу

${ ./bench/overview.md }

## Колдонуу жана интерфейс

```rust
//! hio runtime'нда эки тутумдуу UDP көп жолдук сессия түзүп, бир агым жөнөтүү демонстрациясы.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Сервер 0-портта эки UDP тутумун байлайт, accept кийин гана чыныгы портту ээлейт
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Клиент оорунук дареги менен эки тутумду байлайт жана сервердин чыныгы дареги менен симметриялуу эки жолду түзөт
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Бир тартиптүү жылдам агымды ачат, жөнөткөндөн кийин дароо FIN менен жазуу тарапын жабытат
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
    println!("{} байт кабыл алынды", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Толук кодду [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs) караңыз.

### `SlabPage` жана `LocalSlabPool`

`SlabPage` — потокко жакын arenaдан алынган кайра колдонула турган бет, `SLAB_CAP` 2 КиБ. Ал `mpath_link::OwnedBuf`'ту иштейт жана баш курсору менен резервдик мейкиндикти белгилейт:

- `clear` / `copy_from` / `try_copy_from`: бир эле жадакты кайра колдонуп мазмунду жаңыдан жазуу.
- `reserve_head` / `advance` / `unadvance`: тутумда ордунда баш кошуу/алып салуу, жүктөмдү жылдырбайт.
- `prepare_for_rx` / `prepare_len`: кабыл алуудан муун узундугун жана жазылуучу аралыкты жыйноо.

`LocalSlabPool::new(prealloc)` arena'ны алдын ала бөлөт, `take` негизги бетти берет, `take_for(cap)` `cap`'ке ылайык эң кичине бетти берет, `SlabPage` `Drop` менен дароо пулга кайтарылат, `trim_idle_rss` бош кезде физикалык беттерди системага кайтарат.

### UDP жана TCP ташуучулары

`HioUdpLink` кооптунгUDP socket'ту каптап, `AsyncLink<SlabPage>`'ту иштейт:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: бир socket же ырааттуу порт пулу.
- `bind_reuse_port`: көп ядрolu worker'лор үчүн бир эле порту орток колдонуу, kernel агым боюнча бөлүштүрөт.
- Конструкторда GSO жана Linux `UDP_GRO` текшерилет; `with_mtu` жарыяланган жол MTU'ну өзгөртөт.
- `set_ttl` IPv4 TTL же IPv6 секирүү санын коёт, `set_ecn` чыгуучу ECN белгисин алмаштырат.

`TcpLink` `[u16_be узундук | жүктөм]` кадрлоочу ишенимдүү агым берет, `LinkCaps::RELIABLE_STREAM`'ду жарыялап жана 2 байт резервдик баш жана нөл-копия `BytesMut` адаптация аркылуу кадрлоочу жөнөтүү/кабыл алышты колдойт (кашында `recv_frame_bytes_mut` башкаруучу `BytesMut` кадрды түзүп алат). `connect` тутумду түзөт, `connect_reuse` жана `sim_open_reuse` TCP бир убакта ачууну колдойт, `TcpListener::bind` жана `accept` байланыш кабыл алат. `TcpError` жана `TcpResult` каталарды жыйноот.

### `HioMpConn` жана `HioMpListener`

`HioMpConn` — бир сессия байланыш колу, негизги реактор жабылганга чейин ишке улгашат:

- `connect(link_li, peer_addr_li, cfg)`: клиент жанашуу, жолдор `(link, peer_addr)` жуптары менен түзүлөт.
- `listen(link_li, cfg)`: сервер байланган тутумда сессия түзөт.
- `from_punched(role, path_li, cfg)`: пичингден алынган `PunchedPath`'ту түз колдонот, жергиликтүү жана алыскы даректер бир-бирине ыңгайлуу болот.
- `handle()`: башка ядролук worker'лор үчүн `&MpShardHandle`'ду алат.
- `local_addr_li()`: негизги тутум байланыш дареги.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: иштеп жаткан сессияга ысык жол кошуу.
- `path_delivered_li()` / `path_rx_byte_li()`: жол боюнча acked / RX байттарын жыйноо.
- `telemetry()`: карымсыз telemetry окуу колу.
- `into_handle()`: колду жутат, `MpShardHandle`'ду башка потокко көчүрүү үчүн алып салат.

`HioMpListener::plan(addr, port_cnt, cfg)` байланыш планын гана белгилейт, `accept` учунда hio runtime ичинде портту байлап жана сервер `HioMpConn<HioUdpLink>`'ту кайтарат; `plan_addr_li` белгиленген дареги кайра колдонушу мүмкүн.

### Орток сессия колу `MpSessionHandle`

`HioMpConn` жана `MuxSessionHandle` экөө тең `Deref` аркылуу `MpSessionHandle`'ду кайра колдонушат, агым, датаграмма, кол алышуу жана статистика ыкмалары бир жолу гана жазылат:

- `open_stream` / `send` / `recv`: ишенимдүү агым.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: ишенимсиз датаграмма.
- `close`: жумшак жабуу.
- `wait_established` / `is_established`: кол алышуунун аяктаганын күтүү же текшерүү.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: статистика жана жолдун моменттук сүрөтү.
- `handle()`: `MpShardHandle` дескрипторун алуу.

### `MpShardHandle`

Ядролор аралык корутиндер менен reactor ортосундагы чектелген дескриптор; `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, даталамаларды жөнөтүү-кабыл алуу жана `close` операцияларын колдойт. Ал `Rc<RefCell<_>>` сессиясынын абалын reactor иштөөчү таласынан тышкары алып чыгуунун алдын алат.

### `HioMpMux` жана `MuxSessionHandle`

`HioMpMux` аралаштырылган сессия ID боюнча биргелешкен UDP порту менен бир TCP угуучу портту кайра колдонот:

- `new(udp_li, tcp_listener_li)`: бир талалуу мультиплекстерди иштетүү.
- `register(key, cfg)`: `ObfsKey` аркылуу сессияны каттоо жана `MuxSessionHandle` кайтаруу.
- `attach_udp_link` / `attach_tcp_link`: роуминг же резервдик ташуучуну бар болгон сессияга туташтыруу.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: башкаруу тегиндеги сурамдар.
- `send_punch`: биргелешкен UDP socket аркылуу аралаштырылган тешик ачуу изилдөө пакетын жөнөтүү.
- `dial_mux_tcp`: каршы тараптын биргелешкен TCP угуучу портуна чалып, аутентификацияны аяктоо.

`MuxSessionHandle` — `HioMpMux` ичинде катталган бир сессиянын дескриптору:

- `session_id()`: катталган сессиянын номери.
- `path_cnt()`: мультиплекстер аркылуу катталган учурдагы жолдордун саны.
- Калган агым, даталама, кол алышуу жана статистика ыкмалары `Deref` аркылуу `MpSessionHandle` дескрипторун кайра колдонот.

`mux_driver_cfg`, `mux_runtime_builder` жана `tcp_rx_cap` сервер тарап үчүн сунушталган конфигурацияларды берет.

### Тешик ачуу хосту

`HioPunchHost` [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) долбоорунун `PunchHost` интерфейсин ишке ашырып, UDP байланыштыруу, порттор пулу, TCP бир убакта ачуу, уктоо жана убакыт көрсөткүчүн камсыздайт; мунун аркасында тешик ачуу стратегияларын түздөн-түз чыныгы socket үстүндө иштетүүгө болот.

`ObfsPunchHost::new(key, dir_client)` анын үстүнө дагы бир [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) катмарын коюп, бардык тешик ачуу стратегиялары аралаштырылган каналда тунук иштешин камсыздайт; `new_aead256` багытталган AES-256-GCM ачкычын колдонот.

### Тиешелүү crate'тер

- [hio](https://atomgit.com/net3/hio): төмөнкү деңгээлдеги аяктоочу асинхрондуу иштетүүчү чөйрө жана socket.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): көп жолдуу протоколдун абал машинасы.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): канал абстракциясы жана буферлөө trait'и.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): аралаштыруу жана AEAD капчыгы.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): тешик ачуу стратегиялары жана координация.

## Өндүрүмдүүлүктү баалоонун чоо-жайы

${ ./bench/detail.md }
