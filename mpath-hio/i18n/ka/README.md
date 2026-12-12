# hio-ზე დაფუძნებული მრავალმავზუდა ტრანსპორტის ადაპტაციის ფენა

`mpath-hio` sans-I/O [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) სესიას [hio](https://atomgit.com/net3/hio) რუნტაიმთან აკავშირებს.

ერთი reactor ამოცანა ინახავს სესიის მდგომარეობას, რამდენიმე მიღების/გაგზავნის ამოცანა აქტივობს ქვედა ფენის კავშირებს, მრავალშრიანო გამომწვევები reactor-თან საზარაო ფენის ხელშეუწერით კომუნიკაციას აწარმოებენ. ამ კრატმა მხოლოდ ადაპტაციას ახორციელებს: ნულოვანი კოპირების გვერდების პული, UDP/TCP ტრანსპორტი, საზარაო პორტის მრავალპირქმეობა და NAT ხვრელის ამოღების ოსტური; hio-ს რუნტაიმისა და სკეჭვის ხელახლა გაწერას არ ცდილობს.

## პერფორმანსის შედარება

${ ./bench/overview.md }

## გამოყენება და ინტერფეისი

```rust
//! ილუსტრაცია: hio რუნტაიმზე ორკავშირიანი UDP მრავალმავზუდა სესიის გახსნა და ერთი სტრიმის გადაცემა.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // სერვერი ორ UDP კავშირს პორტ 0-ზე ბinde-ებს; რეალურად პორტი მხოლოდ accept-ის შემდეგ იჭირს
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // კლიენტი იმავე მისამართზე ორ კავშირს ბinde-ებს და სერვერის რეალური მისამართით სიმეტრიულ ორ მავზუს ქმნის
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // ზედადრთული სწრაფი სტრიმის გახსნა; გაგზავნის შემდეგ დაუყოვნებლივ FIN-ით წერის მიმართულების დახურვა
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
    println!("მიღებულია {} ბაიტი", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

სრული კოდი ნახეთ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs)-ში.

### `SlabPage` და `LocalSlabPool`

`SlabPage` არის ხელახლა გამოყენებადი გვერდი, რომელიც მოდის თრედად ლოკალურ არენიდან; `SLAB_CAP` არის 2 KiB. იგი ახორციელებს `mpath_link::OwnedBuf`-ს და თავის cursor-ით მითითებულ სივრცეს იმახსოვრებს:

- `clear` / `copy_from` / `try_copy_from`: იმავე მეხსენიერების ბლოკში სივრცის ხელახლა ჩაწერა.
- `reserve_head` / `advance` / `unadvance`: კავშირზე ადგილზე თავის დამატება/მოხსნა, იმუქრის გადაადგილების გარეშე.
- `prepare_for_rx` / `prepare_len`: მიღებამდე სიგრძისა და ჩაწერადი ინტერვალის განგება.

`LocalSlabPool::new(prealloc)` წინასწარ განაწილებს არენას, `take` იღებს ნაგულისხმევ გვერდს, `take_for(cap)` იღებს `cap`-ს აკმყოფად მინიმალურ გვერდს, `SlabPage` `Drop`-თან ერთად დაუყოვნებლივ ბრუნდება პულში, `trim_idle_rss` დასვენებულ პერიოდში ფიზიკურ გვერდებს სისტემას უბრუნებს.

### UDP და TCP ტრანსპორტი

`HioUdpLink` ოპტიმიზებულ UDP სოკეტს ყობავს და ახორციელებს `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: ერთი სოკეტი ან თანმიმდევრული პორტების პული.
- `bind_reuse_port`: მრავალკერძიანი worker-ებისთვის ერთი და იგივე პორტის გაზიარება; კერნელი გადაცემებს სტრიმების მიხედვით ანაწილებს.
- კონსტრუქტორში GSO-სა და Linux `UDP_GRO`-ს გამოიგნობს; `with_mtu` გაცხადებულ pass MTU-ს გადაწერს.
- `set_ttl` IPv4 TTL-ს ან IPv6 ჯაჭვის რაოდენობას აყალიბებს, `set_ecn` გასაქვრივ ECN მონიშვნას გადართვით ცვლის.

`TcpLink` `[u16_be სიგრძე | იმუქრე]` ჩარჩოთი სტაბილურ სტრიმს აძლევს, `LinkCaps::RELIABLE_STREAM`-ს აცხადებს და 2 ბაიტიან მითითებულ თავსა და ნულოვანი კოპირების `BytesMut` ადაპტური ბაფერით ჩარჩოების მიღება/გაგზავნას უზრუნველყოფს (განუხილავი `recv_frame_bytes_mut` პირდაპირ მართვად `BytesMut` ჩარჩოს კვეთს). `connect` კავშირს ქმნის, `connect_reuse` და `sim_open_reuse` TCP ერთდროულ გახსნას უზრუნველყოფს, `TcpListener::bind` და `accept` შეერთებებს იღებს. `TcpError` და `TcpResult` შეცდომებს აჯამებს.

### `HioMpConn` და `HioMpListener`

`HioMpConn` ერთ-სესიური კავშირის ხელშეუწერაა; ქვედა ფენის reactor დახურვამდე მუშაობას აგრძელებს:

- `connect(link_li, peer_addr_li, cfg)`: კლიენტის დიოლატი; მავზუები `(link, peer_addr)` წყლებად ქმნის.
- `listen(link_li, cfg)`: სერვერი უკვე დაბინდილ კავშირზე სესიას ქმნის.
- `from_punched(role, path_li, cfg)`: NAT ხვრელის ამოღებით მიღებულ `PunchedPath`-ს პირდაპირ იყენებს, ლოკალურსა და distants წყვილ-წყვილით შესაბამისობას ინარჩუნებს.
- `handle()`: მრავალკერძიანი worker-ის `&MpShardHandle`-ს იღებს.
- `local_addr_li()`: ქვედა ფენის კავშირის დაბინდილი მისამართი.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: მუშა სესიაში ცოცხალი მავზუს დამატება.
- `path_delivered_li()` / `path_rx_byte_li()`: მავზუზე ack-დადებული / RX ბაიტების საკრები.
- `telemetry()`: არა-შემწეული telemetry წამკითხვის ხელშეუწერა.
- `into_handle()`: ხელშეუწერას იყენებს და `MpShardHandle`-ს იღებს მრავალშრიანო გადატანისთვის.

`HioMpListener::plan(addr, port_cnt, cfg)` მხოლოდ დაბინდვის გეგმას იმახსოვრებს; `accept`-ისას hio რუნტაიმში პორტს ბinde-ებს და სერვერულ `HioMpConn<HioUdpLink>`-ს აბრუნებს; `plan_addr_li` მითითებულ მისამართს ხელახლა იყენებს.

### საზარაო სესიის ხელშეუწერა `MpSessionHandle`

`HioMpConn` და `MuxSessionHandle` ორივე `Deref`-ით `MpSessionHandle`-ს ხელახლა იყენებს; სტრიმის, დატაგრამის, ხელიაღების და სტატისტიკის მეთოდები მხოლოდ ერთხელ ახორციელდება:

- `open_stream` / `send` / `recv`: სტაბილური სტრიმი.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: არასტაბილური დატაგრამი.
- `close`: გამჭვირვალერი დახურვა.
- `wait_established` / `is_established`：ელოდება ან ამოწმებს ხელმოშვეტის დასრულებას.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`：სტატისტიკა და გზის მომენტური სურათი.
- `handle()`：იღებს `MpShardHandle`-ს.

### `MpShardHandle`

ბირთვთაშორის კოროტინებსა და reactor-ს შორის შემოსაზღვრული ჰანდლი, რომელიც მხარს უჭერს `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, დატაგრამების გაგზავნასა და მიღებას, ასევე `close`-ს. ის ხელს უშლის `Rc<RefCell<_>>` სესიის მდგომარეობის reactor-ის ძაფიდან გარეთ გატანას.

### `HioMpMux` და `MuxSessionHandle`

`HioMpMux` შერეული სესიის ID-ების მიხედვით ახდენს საერთო UDP პორტისა და ერთი TCP მსმენელი პორტის ხელახლა გამოყენებას:

- `new(udp_li, tcp_listener_li)`：უშვებს ერთძაფრიან მულტიპლექსორს.
- `register(key, cfg)`：რეგისტრირებს სესიას `ObfsKey`-ით და აბრუნებს `MuxSessionHandle`-ს.
- `attach_udp_link` / `attach_tcp_link`：არსებულ სესიაზე უკავშირებს როვინგის ან უკუდაბრუნების მატარებელს.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`：მართვითი მხარის მოთხოვნები.
- `send_punch`：შერეული პორტის გახსნის პრობის პაკეტს უშვებს საერთო UDP socket-იდან.
- `dial_mux_tcp`：მოპირდაპირე მხარის საერთო TCP მსმენელ პორტს უკავშირდება და ავსრულებს ავტენტიფიკაციას.

`MuxSessionHandle` არის `HioMpMux`-ში დარეგისტრირებული ცალკეული სესიის ჰანდლი:

- `session_id()`：დარეგისტრირებული სესიის ნომერი.
- `path_cnt()`：მულტიპლექსორის მეშვეობით დარეგისტრირებული მიმდინარე გზების რაოდენობა.
- დანარჩენი ნაკადის, დატაგრამების, ხელმოშვეტისა და სტატისტიკის მეთოდები `Deref`-ის მეშვეობით იყენებენ `MpSessionHandle`-ს.

`mux_driver_cfg`, `mux_runtime_builder` და `tcp_rx_cap` სერვერის მხარის რეკომენდებულ კონფიგურაციას გთავაზობენ.

### პორტის გახსნის მასპინძელი

`HioPunchHost` ახორციელებს [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)-ის `PunchHost`-ს და უზრუნველყოფს UDP დაბმას, პორტების კრებს, TCP-ის ერთდროულ გახსნას, ძილსა და საათს, რათა პორტის გახსნის სტრატეგიებმა რეალურ socket-ებზე პირდაპირ მუშაობა შეძლონ.

`ObfsPunchHost::new(key, dir_client)` მასზე დამატებით ფენად მოყენებს [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)-ს, რათა პორტის გახსნის ყველა სტრატეგია შერეულ ბმულზე გამჭვირვალედ იმუშაოს; `new_aead256` იყენებს მიმართულებით AES-256-GCM გასაღებს.

### დაკავშირებული crate-ები

- [hio](https://atomgit.com/net3/hio)：დაბალი დონის დასრულებითი ასინქრონული რუნტაიმი და socket-ები.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：მრავალგზიანი პროტოკოლის მდგომარეობის ავტომატი.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：ბმულის აბსტრაქცია და ბუფერის trait-ები.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)：შერევა და AEAD-შეფუთვა.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：პორტის გახსნის სტრატეგიები და კოორდინაცია.

## წარმადობის შეფასების დეტალები

${ ./bench/detail.md }
