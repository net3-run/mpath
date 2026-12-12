# Тодорхойлогдсон сүлжээ болон NAT симулятор

`mpath-sim` нь олон замын протоколыг цэвэр санах дотор ажиллуулна: виртуал цаг дискрет үйл явдлыг урагшлуулж, 9 төлөвтэй NAT гарц нь тохируулга болон шүүлтээ тодорхойлно; холбоосууд тохиргооны дагуу хойшилт, багц алдалт, хурдны хязгаарлалт үүсгэнэ. Ижил кодоор минутын хэмжээтэй WAN сценарийг миллисекундын дотор гүйцэтгэж, үр дүнг давтан гаргаж болно.

Энэ нь бодит сүлжээний картын холбогдохгүй, асинхрон гүйцэтгэх орчноос ч хамаарахгүй. `SimWorld`-оор дамжуулан зангилаа, сокет, холбоос болон хонгилолтын хостыг ил гаргаж, нэгж болон регрессийн тестүүдэд шууд удирдуулах боломжтой.

## Хэрэглээ ба интерфейс

```rust
//! Тодорхойлогдсон виртуал сүлжээнд гар урсгалыг дуусгаж, нэг урсгал дамжуулахыг үзүүлнэ.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Тогтмол үржүүлэгч нь багц алдалт, хэлбэлзэл болон цаг хугацааны дарааллыг бүрэн давтан гаргах боломжтой болгоно
  let world = SimWorld::new(0x2026_1201);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(40),
    ..Default::default()
  };
  let cli_node = world.add_node(NatType::FullCone, Ipv4Addr::new(198, 51, 100, 1), profile);
  let srv_node = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 2),
    profile,
  );

  // Виртуал сокеттэй холбогдож, серверийн нийтийн IP хаягийг авна
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Хоёр тал гар урсгалаа дуусгах хүртэл виртуал цагийг 2 ms-ээр урагшлуулна
  let step = Duration::from_millis(2);
  while !cli.is_active() || !srv.is_active() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("handshake timeout").into());
    }
  }

  // Нэг урсгал илгээж, эсрэг талд нь уншиж, эцэст нь FIN-ээр дуусгана
  let stream = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(stream, Bytes::from_static(b"hello mpath-sim"))?;
  cli.finish_stream(stream)?;

  let mut got = Vec::new();
  while got.is_empty() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    while let Some(chunk) = srv.poll_chunk() {
      got.extend_from_slice(&chunk.data);
    }
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("transfer timeout").into());
    }
  }
  println!("Виртуал цаг {:?} үед {} байт хүлээн авлаа", world.elapsed(), got.len());
  Ok(())
}
```

Бүрэн кодыг [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs)-аас үзнэ үү.

### `SimWorld`

`SimWorld::new(seed)` нь хуулж болох дэлхийн гарыг үүсгэнэ; ижил үржүүлэгч болон үйлдлийн дараалал ижил үр дүнг гаргана.

- `add_node` / `add_node_with_nat`: зангилаа болон NAT-ын үйлдлийг нэмж, зангилааны ID-г буцаана.
- `bind_socket` / `bind_socket_with_mtu`: зангилаан дээр виртуал UDP эсвэл TCP сокеттэй холбогдоно.
- `node_pub_addr`: зангилааны NAT-ын тохируулгаар гарсан нийтийн хаягийг авна.
- `set_node_profile` / `set_socket_profile`: холбоосны параметрийг солино.
- `set_blackout` / `set_socket_blackout`: холбоос тасарсныг загварчилна.
- `rebind_nat`: зангилааны нийтийн IP-г солиж, явган холбогдох сценарийг загварчилна.
- `node_stat`: нийт илгээсэн-хүлээн авсан өгөгдөл, багц алдалт болон ECN-ийн тоог уншина.
- `now` / `elapsed` / `advance_by` / `step`: виртуал цагийг урагшлуулна.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: багцыг барьж, багц бүрийн толгойн мөрийг тэмдэглэнэ.

### `LinkProfile`

Нэг чиглэлтэй холбоосны физик болон операторын шинж чанарыг тодорхойлно; анхдагч утга нь 20 ms-ийн цэвэр холбоос юм:

- `prop_delay`, `jitter`: тархалтын хойшилт болон жигд хэлбэлзэл.
- `bw_bps`, `queue_byte_cap`: DropTail-ын хязгаарлагдмал дамжуулалтын хурд болон дарааллын дээд хязгаар.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: нэг эсвэл хоёр хурдтай шошны хавтгай; багц алдуулах эсвэл ECN тэмдэглэх боломжтой.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: бие даасан багц алдалт болон Gilbert-Elliott-ын цуваа алдалт.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: эмх замбараагүй дараалал болон хүнд сүүлчийн хойшилтын оргил.
- `ack_compress_span`: жижиг ACK-уудыг нэгтгэнэ.
- `blackout`, `block_udp`, `mtu`: холбоос тасралт, зөвхөн UDP-г хаах, замын MTU-ын хар цоорхой.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel-ын идэвхтэй дарааллын удирдлага.
- `tcp_rto`: найдвартай TCP-ийн зөөврийн сегмент алдсаны дараах дахин илгээх хүлээлтийн хугацаа.

`SimLinkStat` нь чиглэл бүрээр илгээсэн-хүлээн авсан байт/багцын тоог, мөн санамсаргүй, дараалал, шошны хавтгай, NAT, MTU, CoDel, хар цоорхой зэрэг шалтгаанаар алдсан тоог, ECN тэмдэглэгээ болон TCP-ийн дахин илгээлтийн тоог нэгтгэнэ.

### `SimNat`

`SimNat` нь `NatType`-аар чиглүүлдэг бодит төлөвтэй гарц юм: конусан NAT-д эцсийн цэгээс үл хамаарах тохируулгыг хадгалж, симметрик NAT-д зорилгын хослолоор порт хуваарилна; мөн эцсийн цэгээс үл хамаарах, хаягаас хамаарах, портноос хамаарах орох шүүлтүүдийг тус тус хэрэгжүүлнэ. `with_port_range` нь тохируулгын портын орон зайг нарийсгах эсвэл сулруулж, хатуу симметрик сценарийг үүсгэх боломжтой.

### Сессийг ажиллуулах

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: нэг хос сессийн илгээх-хүлээн авах болон таймерийг урагшлуулна.
- `drive_flow_li(world, flow_li, step)`: ижил хязгаарлагдмал зангилааг хуваалцдаг олон `SimFlow`-ыг нэгэн зэрэг урагшлуулна.
- `run_pair(world, future_a, future_b, max_sim_dur)`: виртуал цаг дээр хоёр future-ыг зэрэгцээ асуулж, хонгилолтын холбоо зэрэг асинхрон процессын тохиолдолд тохиромжтой.

### Хонгилолтын холбоо болон ретранслятор

`world.host(node_id)` нь `SimPunchHost`-ыг буцаах бөгөөд `mpath_punch::PunchHost`-ыг хэрэгжүүлж, бодит хонгилолтын холбооны стратегийг симуляцийн зангилаан дээр ажиллуулах боломжтой болгоно. `SimControlPair::new(world, ep_a, ep_b, one_way)` нь тархалтын хойшилттой хяналтын сувгийн хосыг үүсгэж, `ControlChannel` болон `PunchSignal`-ыг хоёуланг нь хэрэгжүүлнэ.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` нь дурын холбоосонд 4 байтын `ChannelData` толгой нэмж, сувгаар дамжуулан ретрансляцийн траффикт хуваарилна; `RelayQueue::push_drop_oldest` болон `PushOutcome` нь хязгаарлагдмал дараалал болон хаях стратегийг хангаж, `ChannelDataHdr` нь толгойн кодчлол, тайланчлалыг хариуцна.

### Багц барих ба мөрийг тэмдэглэх

`PcapWriter` нь libpcap форматаар бичиж, Wireshark-аар шалгах боломжтой; `SimPacketTrace` нь илгээгдсэн багц бүрийн зангилаа, багцын төрөл, дарааллын дугаар болон уртыг тэмдэглэж, баталгааны зардал болон FEC-ийн харьцааг шалгахад ашиглана.

### Холбогдох crate-ууд

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：Туршигдаж буй sans-I/O сесс.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Холболт болон буферийн абстракц.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT-ын төрлийн тодорхойлолт.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Симуляцийн хост дээр хонгил нээх стратегийг ажиллуулах.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Ижил сессийн бодит runtime дээрх хэрэгжилт.
