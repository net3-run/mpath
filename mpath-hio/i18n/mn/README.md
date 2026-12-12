# hio дээр суурилсан олон замаар дамжих дамжуулалтын зохицлын давхарга

`mpath-hio` нь sans-I/O-ийн [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) хугацааг [hio](https://atomgit.com/net3/hio) ажиллагаанд холбодог.

Нэг reactor даалгавар хугацааны төлөвийг хадгалдаг, хэд хэдэн илгээх/амассан даалгавар доод давхаргийн холбоог удирддаг, шугам хооронд дууддаг тал нь заасантай хуваасан хүртээ ашиглан reactor-тэй харилцан ярилцана. Энэ crate нь зөвхөн зохицол хийнэ: тэг хуулбарын хуудасны нөөц, UDP/TCP дамжуулагч, хуваасан портын олонлоос хэрэглэх болон шүргээх хост; hio-ийн ажиллагаа болон удирдлагыг дахин бүтээхгүй.

## Үйл ажиллалын харьцуулалт

${ ./bench/overview.md }

## Хэрэглээ болон интерфейс

```rust
//! hio ажиллагаанд давхар холбоотой UDP олон замаар дамжих хугацааг байгуулж нэг урсгыг дамжуулахыг харуулах.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Сервер нь 0 портын дорхоох давхар UDP холбоог холбосон, зөвхөн accept-ийн дараа л бодит порт эзэлнэ
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Клиент нь ижил хаягт давхар холбоог холбосон, серверийн бодит хаягаар тэгш хэмжээтэй хоёр замаар байгуулна
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Эрэмбэтэй хурдны нэг урсгийг нээж, илгээснээс дараа л FIN-тэй бичлэх чиглэлийг хаана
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
    println!("{} байт хүлээсэн", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Бүрэн кодыг [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs) харна уу.

### `SlabPage` ба `LocalSlabPool`

`SlabPage` нь шугамны дотоодхон ареныг олонлоос хэрэглэх хуудас, `SLAB_CAP` нь 2 КиБ. Энэ нь `mpath_link::OwnedBuf`-ийг гүйцэтгэж, толгойн курсорой зайг бичнэ:

- `clear` / `copy_from` / `try_copy_from`: ижил хэсгийн санахыг дахин ашиглан агуулгыг бичнэ.
- `reserve_head` / `advance` / `unadvance`: холбооны үүсгэлэн дээр толгой нэмэх, хасах, ачааллыг зөөхгүй.
- `prepare_for_rx` / `prepare_len`: хүлээхээс өмнө урт болон бичлэг боломжит бүсийг эмзэглэнэ.

`LocalSlabPool::new(prealloc)` нь ареныг урьдчилан зарлаж, `take` нь стандарт хуудас хурааж, `take_for(cap)` нь `cap`-ыг багтаах хамгийн бага хуудас хурааж, `SlabPage` нь `Drop`-ын үед шууд нөөц рүү буцааж, `trim_idle_rss` нь ажиллагаагүй үед бодит хуудасыг системд буцаана.

### UDP ба TCP дамжуулагч

`HioUdpLink` нь тоосон UDP сокетыг хөргөж, `AsyncLink<SlabPage>`-ийг гүйцэтгэдэг:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: ганц сокет эсвэл дараалсан портын нөөц.
- `bind_reuse_port`: олон цэгийн worker-д нэг ижил портыг хуваасан, ындер нь урсгаар зарлагаалж өгнө.
- Уяндаахдаа GSO болон Linux-ийн `UDP_GRO`-ийг шалгаж; `with_mtu` нь зарласан замны MTU-ийг урьдчилан хууилах.
- `set_ttl` нь IPv4 TTL эсвэл IPv6 цохолтоо тохирох, `set_ecn` нь гадагшаа ECN тэмдгийг унах.

`TcpLink` нь `[u16_be урт | ачаалал]` хуваасан хүрээтэй найдвартай урсгийг хангадаг, `LinkCaps::RELIABLE_STREAM`-ийг зарлагасан, 2 байтны урьдчилан зарсан толгой болон тэг хуулбар `BytesMut` зохицол буферээр хүрээтэй илгээх/амассан дэмжлэгтэй (мөн `recv_frame_bytes_mut` нь шууд хяналтын `BytesMut` хүрээг хатгаж өгнө). `connect` нь холбоог байгуулна, `connect_reuse` болон `sim_open_reuse` нь TCP-ийн нэгэн зэрэг нээх дэмжлэгтэй, `TcpListener::bind` болон `accept` нь холбоог хүлээн авна. `TcpError` болон `TcpResult` нь алдааг эмзэглэнэ.

### `HioMpConn` ба `HioMpListener`

`HioMpConn` нь нэг хугацааны холбооны хүртээ, доод давхаргийн reactor нь хаагагдах хүртэл ажиллаж байнга:

- `connect(link_li, peer_addr_li, cfg)`: клиент дуудлага хийнэ, замаар `(link, peer_addr)`-аар пэйрээр байгуулна.
- `listen(link_li, cfg)`: сервер нь холбосон холбоон дээр хугацааг байгуулна.
- `from_punched(role, path_li, cfg)`: шууд шүргээхээр авсан `PunchedPath`-ыг ашиглаж, дотоод ба хол зургаар нэг-нэгээр тохирох.
- `handle()`: цэг хооронд worker-ийн `&MpShardHandle`-ыг хураана.
- `local_addr_li()`: доод давхаргийн холбооны холбосон хаяг.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: ажиллаж буй хугацаанд дулаан замаар нэмнэ.
- `path_delivered_li()` / `path_rx_byte_li()`: замаар acked / RX байтыг нийлбэрлэнэ.
- `telemetry()`: хадгалдаггүй telemetry унших хүртээ.
- `into_handle()`: хүртээг хэрэглэж, `MpShardHandle`-ыг хурааж шугам хооронд зөөх.

`HioMpListener::plan(addr, port_cnt, cfg)` нь зөвхөн холбооны төлөвлөгөөг бичиж, `accept`-д hio ажиллагаан дотор портыг холбосон, серверийн `HioMpConn<HioUdpLink>`-ийг буцааж өгнө; `plan_addr_li` нь тодорхой хаягийг дахин ашиглах боломжтой.

### Хуваасан хугацааны хүртээ `MpSessionHandle`

`HioMpConn` болон `MuxSessionHandle` нь `Deref`-ээр `MpSessionHandle`-ыг дахин ашиглаж, урсгаар, датаграм, дархлаа болон тооцооны аргыг зөвхөн нэг удаа гүйцэтгэдэг:

- `open_stream` / `send` / `recv`: найдвартай урсгаар.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: найдваргүй датаграм.
- `close`: гоёоор хаах.
- `wait_established` / `is_established`：гарантаа дууссаныг хүлээх эсвэл шалгах.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`：статистик болон замын агшин зураг.
- `handle()`：`MpShardHandle`-ийг авах.

### `MpShardHandle`

Цөм хоорондын корутин болон reactor-ын хоорондох хязгаарлагдмал дескриптор бөгөөд `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, датаграм илгээх-авах болон `close`-ийг дэмжинэ. Энэ нь `Rc<RefCell<_>>` сессийн төлөвийг reactor-ын потокоос гадуур гаргахаас сэргийлнэ.

### `HioMpMux` болон `MuxSessionHandle`

`HioMpMux` нь холилсон сессийн ID-аар хамтарсан UDP порт болон нэг TCP сонсогч портыг хуваалцан ашиглана:

- `new(udp_li, tcp_listener_li)`：нэг потокийн мультиплексорыг ажиллуулах.
- `register(key, cfg)`：`ObfsKey`-ээр сессийг бүртгэж, `MuxSessionHandle` буцаана.
- `attach_udp_link` / `attach_tcp_link`：роуминг эсвэл буцах зөөгчийг бэлэн сессэд холбох.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`：захиргааны мэдээлэл шалгах.
- `send_punch`：хамтарсан UDP socket-оос холилсон нүх нээх илрүүлэх багцыг илгээх.
- `dial_mux_tcp`：эсрэг талын хамтарсан TCP сонсогч порт руу залгаж, баталгаажуулалтыг дуусгах.

`MuxSessionHandle` нь `HioMpMux`-д бүртгэгдсэн нэг сессийн дескриптор:

- `session_id()`：бүртгэгдсэн сессийн дугаар.
- `path_cnt()`：мультиплексороор бүртгэгдсэн одоогийн замын тоо.
- Үлдсэн урсгал, датаграм, гарантааж болон статистикийн аргууд `Deref`-ээр дамжуулан `MpSessionHandle`-ийг хуваалцан ашиглана.

`mux_driver_cfg`, `mux_runtime_builder` болон `tcp_rx_cap` нь сервер талын санал болгодог тохиргоог өгнө.

### Нүх нээх хост

`HioPunchHost` нь [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)-ийн `PunchHost`-ийг хэрэгжүүлж, UDP холболт, портын багц, TCP-ийн зэрэгцээ нээлт, нойр болон цагийг хангаж, нүх нээх бодлогыг бодит socket дээр шууд ажиллуулах боломжтой болгоно.

`ObfsPunchHost::new(key, dir_client)` нь дээрх дээр [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)-ийг нэмж бүрхэж, бүх нүх нээх бодлогыг холилсон холболтод ил тодоор ажиллуулах боломжтой болгоно; `new_aead256` нь чиглэлт AES-256-GCM түлхүүр ашиглана.

### Холбогдох crate-ууд

- [hio](https://atomgit.com/net3/hio)：доод түвшний дуусгах төрлийн асинхрон гүйцэтгэгч болон socket.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：олон замын протоколын төлөвийн автомат.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：холболтын абстракц болон буферийн trait.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)：холилт болон AEAD бүрхүүлэлт.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：нүх нээх бодлого болон зохицуулалт.

## Гүйцэтгэлийн үнэлгээний дэлгэрэнгүй

${ ./bench/detail.md }
