# hio-ի վրա հիմնված բազմուղի փոխանցման հարմարեցման շերտ

`mpath-hio`-ը sans-I/O-ի [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) սեսիաները միացնում է [hio](https://atomgit.com/net3/hio) ռանթայմին։

Մեկ reactor առաջադրանք պահում է սեսիայի վիճակը, մի քանի ուղարկման-ընդունման առաջադրանքներ վարում են հիմքային կապուղիները, իսկ թրեդների միջև գործող կանչողները հաղորդակցվում են reactor-ի հետ սահմանափակ չափի բեկորային բռնակների միջոցով։ Այս crate-ը զբաղվում է միայն հարմարեցմամբ՝ զրոյական պատճենման էջերի լողավազան, UDP/TCP կրիչներ, ընդհանուր պորտի մուլտիպլեքսավորում և hole punching-ի հոսթ, և չի կրկնում hio-ի ռանթայմն ու պլանավորումը։

## Արտադրողականության համեմատություն

${ ./bench/overview.md }

## Օգտագործում և ինտերֆեյս

```rust
//! Ցուցադրում է, թե ինչպես hio ռանթայմի վրա ստեղծել երկկապուղի UDP բազմուղի սեսիա և փոխանցել մեկ հոսք։

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Սերվերը 0 պորտի վրա կապում է երկու UDP կապուղի, և պորտն իրականում զբաղեցվում է միայն accept-ից հետո
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Հաճախորդը նույն հասցեով կապում է երկու կապուղի և սերվերի փաստացի հասցեով ստեղծում է երկու համաչափ ուղի
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Բացում է հերթականացված արագընթաց հոսք և ուղարկելուց անմիջապես հետո FIN-ով փակում գրման ուղղությունը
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
    println!("Ստացվել է {} բայթ", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Ամբողջական կոդը տես [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs)-ում։

### `SlabPage` և `LocalSlabPool`

`SlabPage`-ը թրեդի լոկալ arena-ից վերցված վերօգտագործելի էջ է, `SLAB_CAP`-ը՝ 2 KiB։ Այն իրականացնում է `mpath_link::OwnedBuf` և գլխային կուրսորով գրանցում վերապահված տարածքը․

- `clear` / `copy_from` / `try_copy_from`․ վերօգտագործելով նույն հիշողությունը՝ վերագրում են բովանդակությունը։
- `reserve_head` / `advance` / `unadvance`․ կապուղու վրա տեղում ավելացնում և հեռացնում են գլուխը՝ առանց բեռը տեղափոխելու։
- `prepare_for_rx` / `prepare_len`․ ընդունելուց առաջ հավասարեցնում են երկարությունն ու գրելի տիրույթը։

`LocalSlabPool::new(prealloc)`-ը նախապես հատկացնում է arena-ն, `take`-ը վերցնում է կանխադրված էջը, `take_for(cap)`-ը՝ `cap`-ը տեղավորող ամենափոքր էջը, `SlabPage`-ը `Drop`-ի հետ անմիջապես վերադառնում է լողավազան, իսկ `trim_idle_rss`-ը պարապ ժամանակ ֆիզիկական էջերը վերադարձնում է համակարգին։

### UDP և TCP կրիչներ

`HioUdpLink`-ը փաթաթում է լավ կարգավորված UDP socket և իրականացնում է `AsyncLink<SlabPage>`․

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`․ մեկ socket կամ հաջորդական պորտերի լողավազան։
- `bind_reuse_port`․ բազմամիջուկ worker-ների համար կիսում է նույն պորտը՝ հոսքերով բաշխումը թողնելով միջուկին։
- Կառուցման պահին հայտնաբերվում են GSO-ն և Linux-ի `UDP_GRO`-ն․ `with_mtu`-ը վերաորոշում է հայտարարված ուղու MTU-ն։
- `set_ttl`-ը սահմանում է IPv4 TTL կամ IPv6-ի թռիչքների քանակը, `set_ecn`-ը փոխում է ելքային ECN նշանները։

`TcpLink`-ը տրամադրում է `[u16_be երկարություն | բեռ]` բեկորավորմամբ հուսալի հոսք, հայտարարում է `LinkCaps::RELIABLE_STREAM` և 2 բայթանոց վերապահված գլխի ու զրոյական պատճենման `BytesMut` հարմարեցված բուֆերի միջոցով ապահովում բեկորավորված ուղարկում-ընդունում (լրացուցիչ տրամադրվում է `recv_frame_bytes_mut`՝ ուղղակիորեն կտրելու կառավարվող `BytesMut` կադրեր)։ `connect`-ը ստեղծում է կապ, `connect_reuse`-ն ու `sim_open_reuse`-ն աջակցում են TCP-ի միաժամանակյա բացմանը, `TcpListener::bind`-ն ու `accept`-ը ընդունում են միացումներ։ `TcpError`-ն ու `TcpResult`-ը ամփոփում են սխալները։

### `HioMpConn` և `HioMpListener`

`HioMpConn`-ը մեկ սեսիայի միացման բռնակ է, հիմքային reactor-ը շարունակում է աշխատել մինչև փակվելը․

- `connect(link_li, peer_addr_li, cfg)`․ հաճախորդի հավաքում, ուղիները ստեղծվում են `(link, peer_addr)` զույգերով։
- `listen(link_li, cfg)`․ սերվերը սեսիա է ստեղծում արդեն կապված կապուղիների վրա։
- `from_punched(role, path_li, cfg)`․ ուղղակիորեն օգտագործում է hole punching-ից ստացված `PunchedPath`-ը՝ պահպանելով լոկալ և հեռավոր կողմերի մեկ-մեկ համապատասխանությունը։
- `handle()`․ ստանում է `&MpShardHandle` միջուկների միջև աշխատող worker-ների համար։
- `local_addr_li()`․ հիմքային կապուղու կապման հասցեն։
- `path_adder()` / `add_punched_path` / `add_punched_path_li`․ աշխատող սեսիային թեժ ավելացնում են ուղիներ։
- `path_delivered_li()` / `path_rx_byte_li()`․ ուղի առ ուղի կուտակում են acked / RX բայթերը։
- `telemetry()`․ telemetry-ն չպահող ընթերցման բռնակ։
- `into_handle()`․ սպառում է բռնակը և վերցնում `MpShardHandle`-ը՝ թրեդների միջև տեղափոխելու համար։

`HioMpListener::plan(addr, port_cnt, cfg)`-ը միայն գրանցում է կապման պլանը, `accept`-ի պահին hio ռանթայմի ներսում կապում է պորտերը և վերադարձնում սերվերի `HioMpConn<HioUdpLink>`-ը․ `plan_addr_li`-ն կարող է վերօգտագործել նշված հասցեն։

### Համատեղ սեսիայի բռնակ `MpSessionHandle`

`HioMpConn`-ն ու `MuxSessionHandle`-ը `Deref`-ի միջոցով վերօգտագործում են `MpSessionHandle`-ը, հոսքի, դատագրամների, ձեռքսեղմման և վիճակագրության մեթոդները իրականացվում են միայն մեկ անգամ․

- `open_stream` / `send` / `recv`․ հուսալի հոսք։
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`․ անհուսալի դատագրամներ։
- `close`․ նրբագեղ փակում։
- `wait_established` / `is_established`․ սպասել կամ ստուգել կապի հաստատման ավարտը։
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`․ վիճակագրություն և ուղու պատկեր։
- `handle()`․ ստանալ `MpShardHandle`։

### `MpShardHandle`

միջուկային կոռուտինների և reactor-ի միջև սահմանափակված ձեռնարկ, որը աջակցում է `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, դատարկների ուղարկման-ընդունման և `close` գործողություններին։ Այն խուսափում է `Rc<RefCell<_>>` սեսիոնային վիճակը դուրս բերել reactor-ի հոսքից։

### `HioMpMux` և `MuxSessionHandle`

`HioMpMux`-ը խառնված սեսիոնային ID-ների հիման վրա կրկնակի օգտագործում է կիսապարտադիր UDP պորտ և մեկ TCP լսող պորտ․

- `new(udp_li, tcp_listener_li)`․ մեկհոսքային բազմապատկիչի գործարկում։
- `register(key, cfg)`․ սեսիոնի գրանցում `ObfsKey`-ով, որի արդյունքում վերադարձվում է `MuxSessionHandle`։
- `attach_udp_link` / `attach_tcp_link`․ ռոումինգային կամ հետընթացի կրիչի կցում առկա սեսիոնին։
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`․ կառավարման մակերևույթի հարցումներ։
- `send_punch`․ խառնված ծակոցային հայտնաբերման փաթեթի ուղարկում կիսապարտադիր UDP socket-ից։
- `dial_mux_tcp`․ հարևան կողմի կիսապարտադիր TCP լսող պորտին կապ հաստատել և հավաստագրումն ավարտել։

`MuxSessionHandle`-ը `HioMpMux`-ում գրանցված մեկ սեսիոնի ձեռնարկ է․

- `session_id()`․ գրանցված սեսիոնի համարը։
- `path_cnt()`․ բազմապատկիչի միջոցով գրանցված ներկայիս ուղիների քանակը։
- մնացած հոսքի, դատարկների, կապի հաստատման և վիճակագրության մեթոդները `Deref`-ի միջոցով կրկնակի օգտագործում են `MpSessionHandle`։

`mux_driver_cfg`, `mux_runtime_builder` և `tcp_rx_cap`-ը տրամադրում են սերվերի համար առաջարկվող կարգավորումները։

### Ծակոցային հյուրընկալող

`HioPunchHost`-ն իրականացնում է [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)-ի `PunchHost`-ը՝ ապահովելով UDP կապում, պորտերի խումբ, TCP-ի միաժամանակյա բացում, քուն և ժամացույց, ինչը թույլ է տալիս ծակոցային ռազմավարություններին անմիջապես աշխատել իրական socket-ների վրա։

`ObfsPunchHost::new(key, dir_client)`-ը դրա վրա ավելացնում է [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)-ի մեկ շերտ՝ թույլ տալով բոլոր ծակոցային ռազմավարություններին թափանցիկ աշխատել խառնված կապի վրա․ `new_aead256`-ն օգտագործում է ուղղորդված AES-256-GCM բանալի։

### Առնչվող crate-ներ

- [hio](https://atomgit.com/net3/hio)․ հիմքում ընկած ավարտվող ասինխրոն ռունտայմ և socket։
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)․ բազմուղի արձանագրության վիճակային մեքենա։
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)․ կապի աբստրակցիա և բուֆերային trait։
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)․ խառնում և AEAD փաթեթավորում։
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)․ ծակոցային ռազմավարություններ և համակարգում։

## Գործունեության գնահատման մանրամասներ

${ ./bench/detail.md }
