# Шматпутковы транспартацыйны адаптацыйны слой на аснове hio

`mpath-hio` злучае без-I/O сесіі [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) з ртучным асяроддзем [hio](https://atomgit.com/net3/hio).

Адна задача рэактара трымае стан сесіі, некалькі задач адпраўкі і прыёму кіруюць базавымі сувязямі, паміжнітковыя заклікальнікі камунікуюць з рэактарам праз абмежаваныя хэндлы шардаў. Гэта crate выконвае толькі адаптацыю: пул старонак без копіявання, UDP/TCP носяцелі, мультыплексінг агульных портаў і гаспадар прабіцця дырак, не паўтараючы рэалізацыю ртучнага асяроддзя і расцяджэння hio.

## Параўнанне выконвання

${ ./bench/overview.md }

## Выкарыстанне і інтэрфейс

```rust
//! Дэманстрацыя ўстановкі двухсувязной UDP шматпутковай сесіі на ртучным асяроддзі hio і перадачы аднаго патоку.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Сервэр прывязвае дзве UDP-сувязі да порта 0, рэальнае заняццё порта адбываецца толькі пасля accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Клиент прывязвае дзве сувязі да таго ж адраса і ўсталёўвае сіметрычныя два шляхі па рэальным адрасе сервера
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Адчыняе адзін упарадкаваны хуткі паток, адпраўляе і неадкладна зачыняе пісьмовы бок з FIN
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
    println!("Прынята {} байтоў", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Поўны код знаходзіцца ў [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` і `LocalSlabPool`

`SlabPage` — паўторна выкарыстоўная старонка з нітковай лакальнай арэны, `SLAB_CAP` складае 2 КіБ. Яна рэалізуе `mpath_link::OwnedBuf` і выкарыстоўвае курсор загалаўкі для запісу зарэзерваванага прасторы:

- `clear` / `copy_from` / `try_copy_from`: перапісвае змесц у той жа блок памяці.
- `reserve_head` / `advance` / `unadvance`: дадае і прыбірае загалаўку на месцы ў сувязі, без пераносу нагрузкі.
- `prepare_for_rx` / `prepare_len`: падрыхтоўка даўжыні і пісьмальнага інтэрвалу перад прыёмам.

`LocalSlabPool::new(prealloc)` прадваральна выдзяляе арэнту, `take` вяртае старонку па змаўчанні, `take_for(cap)` вяртае мінімальную старонку, якая ўмешчае `cap`, `SlabPage` неадкладна вяртаецца ў пул пры `Drop`, `trim_idle_rss` вяртае фізічныя старонкі сістэме ў мірнавым стане.

### UDP- і TCP-носяцелі

`HioUdpLink` ахоплівае адаптаваны UDP-сокэтка, рэалізуе `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: адзін сокэтка або паслядоўны пул портаў.
- `bind_reuse_port`: супольны порт для шматядравых працоўнікаў, ядро размеркаваць па паток.
- Пры стварэнні даследуе GSO і Linux `UDP_GRO`; `with_mtu` перапісвае паведамленны PATH MTU.
- `set_ttl` задае IPv4 TTL або IPv6-скок, `set_ecn` пераключае выхаднае ECN-азначэнне.

`TcpLink` дае надзейны паток з кадраваннем `[u16_be даўжыня | нагрузка]`, абвяшчае `LinkCaps::RELIABLE_STREAM` і праз 2-байтавую зарэзерваваную загалаўку і нульовае копіяванне адаптар `BytesMut` падтрымлівае кадраваныя прыём і адпраўку (акрамя таго прапануе `recv_frame_bytes_mut` для прамой выразкі кіравальнай `BytesMut` кадра). `connect` ўсталёўвае сувязь, `connect_reuse` і `sim_open_reuse` падтрымліваюць адначасовае адчыненне TCP, `TcpListener::bind` і `accept` прымаюць злучэнні. `TcpError` і `TcpResult` аб'ядноўваюць памылкі.

### `HioMpConn` і `HioMpListener`

`HioMpConn` — хэндл злучэння адной сесіі, базавы рэактар працуе да закрыцця:

- `connect(link_li, peer_addr_li, cfg)`: кліенцкі дыянал, шляхі ўсталёўваюцца парамі `(link, peer_addr)`.
- `listen(link_li, cfg)`: сервер побуджае сесію на ўжо прывязаных сувязях.
- `from_punched(role, path_li, cfg)`: непасрэднае выкарыстанне атрыманага прабіццём дырак `PunchedPath`, з захаваннем адна-да-адна адпаведнасці лакальных і аддаленых.
- `handle()`: атрымлівае `&MpShardHandle` паміжядравага працоўніка.
- `local_addr_li()`: адрас прывязкі базавых сувязей.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: гарачае даданне шляхоў да працуючай сесіі.
- `path_delivered_li()` / `path_rx_byte_li()`: паслядоўнае назапашванне acked / RX-байтоў па кожным шлуху.
- `telemetry()`: нетрымачны хэндл чытання тэлеметрыі.
- `into_handle()`: спажывае хэндл, забірае `MpShardHandle` для паміжніткавага перамяшчэння.

`HioMpListener::plan(addr, port_cnt, cfg)` толькі запісвае план прывязкі, пры `accept` прывязвае порты ўнутры ртучнага асяроддзя hio і вяртае серверны `HioMpConn<HioUdpLink>`; `plan_addr_li` дазваляе пера выкарыстоўваць зададзены адрас.

### Супольны хэндл сесіі `MpSessionHandle`

`HioMpConn` і `MuxSessionHandle` абодва праз `Deref` выкарыстоўваюць `MpSessionHandle`, метады патокаў, датаграм, рукашчаўкі і статыстыкі рэалізуюцца толькі адзін раз:

- `open_stream` / `send` / `recv`: надзейныя патокі.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: ненадзейныя датаграмы.
- `close`: лагоднае зачыненне.
- `wait_established` / `is_established`: чаканне або апытанне завяршэння ўстанаўлення злучэння.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: статыстыка і здымкі стану шляхоў.
- `handle()`: атрыманне `MpShardHandle`.

### `MpShardHandle`

Абмежаваныя хэндлы паміж міжядзернымі каруцінамі і reactor, якія падтрымліваюць `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, адпраўку і прыём даграм, а таксама `close`. Гэта пазбаджае ад вынясення стану сесіі `Rc<RefCell<_>>` за межы патоку reactor.

### `HioMpMux` і `MuxSessionHandle`

`HioMpMux` па ідэнтыфікатары зашыфраванай сесіі выкарыстоўвае агульны UDP-порт і адзін TCP-порт для праслухоўвання:

- `new(udp_li, tcp_listener_li)`: запуск аднатрадовага дэмуля.
- `register(key, cfg)`: рэгістрацыя сесіі з дапамогай `ObfsKey`; вяртае `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: далучэнне вандроўнага або рэзервовага носьбіта да існай сесіі.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: запыты кіравальнай паверхні.
- `send_punch`: адпраўка з агульнага UDP-сокета зашыфраванай даследчыцкай пачаты для прабівання.
- `dial_mux_tcp`: званок на агульны TCP-порт праслухоўвання на аддаленым баку і завяршэнне аўтэнтыфікацыі.

`MuxSessionHandle` — хэндл адной сесіі, зарэгістраванай у `HioMpMux`:

- `session_id()`: нумар зарэгістраванай сесіі.
- `path_cnt()`: колькасць бягучых шляхоў, зарэгістраваных праз дэмуля.
- Астатнія метады для патокаў, даграм, устанаўлення злучэння і статыстыкі праз `Deref` перадаюцца `MpSessionHandle`.

`mux_driver_cfg`, `mux_runtime_builder` і `tcp_rx_cap` задаюць рэкамендаваныя налады сервера.

### Гаспадар прабівання

`HioPunchHost` рэалізуе `PunchHost` з [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), прапануючы прывязку UDP, пул портаў, адначасовае адкрыццё TCP, рэжым сну і гадзіннік, што дазваляе стратэгіям прабівання працаваць непасрэдна на рэальных сокетах.

`ObfsPunchHost::new(key, dir_client)` зверху дадае яшчэ адзін узровень [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs), каб усе стратэгіі прабівання празрыста працавалі праз зашыфраваныя каналы; `new_aead256` выкарыстоўвае кіраваныя ключы AES-256-GCM.

### Сумесныя crate

- [hio](https://atomgit.com/net3/hio): асноўны асінхронны рэжым выканання на аснове завершальных аперацый і сокеты.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): машына станаў пратакола шматшляховага злучэння.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): абстракцыі каналаў і трэйты для буфераў.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): зашыфроўка і абгортка AEAD.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): стратэгіі і каардынацыя прабівання.

## Падрабязнасці ацэнкі прадукцыйнасці

${ ./bench/detail.md }
