# Аныкма тармак жана NAT симулятору

`mpath-sim` мультипуть протоколдорун таза эс тутумда иштетет: виртуалдык саат дискреттүү окуяларды алдыга жылдырат, 9 абалдуу NAT шлюзу чагылдырууну жана сүздөөнү аныктайт, каналдар конфигурация боюнча кечигүүнү, пакет жоголууну, ылдамдыктын чектелүүсүн колдонот, бир эле код миллисекунда ичинде мүнөттүү WAN сценарийин жыйынтыкты кайталоого мүмкүн кылып аткарат.

Ал чыныгы NIC-ка байланышпайт, асинхрондук иштетүүчүгө да көз каранды эмес, `SimWorld` аркылуу түйүндөрдү, сокеттерди, каналдарды жана тешик казуу башкаруучусун ачып берет, биримдиктик тесттерге жана регрессиялык учурларга түздөн-түз жеткизүү үчүн.

## Колдонуу жана интерфейс

```rust
//! Аныкма виртуалдык тармакта кол алышууну жүргүзүп бир агымды берүүнү көрсөтүү.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Бекитилген түп пакет жоголууну, терселиштү жана убакыт иретин толук кайталоого мүмкүн кылат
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

  // Виртуалдык сокетти байланыштырып, сервердин публиктик дарегин алуу
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Ар бир кадамда 2 мс виртуалдык убакытты алдыга жылдырып, эки тарап тең кол алышууну аяктаганга чейин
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

  // Бир агымды жөнөтүп каршы тарапта окуу, акыры FIN менен аяктоо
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
  println!("Виртуалдык убакыт {:?} алган {} байт", world.elapsed(), got.len());
  Ok(())
}
```

Толук кодду [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs) дөн көрүүгө болот.

### `SimWorld`

`SimWorld::new(seed)` клондоого болгон дүйнө билдиргичин түзөт, бирдей түп жана аракет ирети бирдей жыйынтыкты берет.

- `add_node` / `add_node_with_nat`: түйүн жана NAT аракеттерин кошуу, түйүн IDсүн кайтарат.
- `bind_socket` / `bind_socket_with_mtu`: түйүндө виртуалдык UDP же TCP сокетти байланыштыруу.
- `node_pub_addr`: түйүн NAT аркылуу чагылдырылган публиктик дарегин кайтарат.
- `set_node_profile` / `set_socket_profile`: канал параметрлерин алмаштыруу.
- `set_blackout` / `set_socket_blackout`: канал үзүлүүсүн симуляциялоо.
- `rebind_nat`: түйүн публиктик IPнi алмаштыруу, кыймылдуулук сценарийлерин камсыз кылуу.
- `node_stat`: жыйналма жөнөтүү/алууну, пакет жоголууну жана ECN эсептөөлөрүн окуу.
- `now` / `elapsed` / `advance_by` / `step`: виртуалдык убакытты алдыга жылдыруу.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: пакеттерди кармоо жана пакет боюнча башкама жолу.

### `LinkProfile`

Бир тараптуу каналдын физикалык жана оператордук өзгөчөлүктөрүн сүрөттөйт, ачык маанилери 20 мс таза каналга барабар:

- `prop_delay`, `jitter`: жайылуу кечигүүсү жана бир калыптуу терселиш.
- `bw_bps`, `queue_byte_cap`: DropTail шейко ылдамдыгы жана кезек чегин.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: бир же эки ылдамдыктагы жетон кадалы, пакет жоголуу же ECN белгилөө мүмкүн.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: көз карашсыз пакет жоголуу жана Gilbert-Elliott жарык пакет жоголуу.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: иреттин бузулушу жана оор куйрук кечигүү чогуулары.
- `ack_compress_span`: кичине ACKтерди бириктирүү.
- `blackout`, `block_udp`, `mtu`: канал үзүлүү, UDP гана тоботуу, жол MTU кара тешик.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel активдүү кезек башкаруу.
- `tcp_rto`: ишенимдүү TCP ташуучунун бөлүк жоголушунан кийинки кайталоо күтүү.

`SimLinkStat` ар бир багыт боюнча жөнөтүү/алуу байт/пакет санын, ошондой эле кокустук, кезек, жетон кадал, NAT, MTU, CoDel, кара тешик жана башка пакет жоголуу себептерин жана ECN белгилерин, TCP кайталоо эсептөөлөрүн жыйнайт.

### `SimNat`

`SimNat` – бул `NatType` боюнча багытталган чыныгы абалдуу шлюз: конус формалуу NAT үчүн чекиттен көз карашсыз чагылдырууну сактайт, симметриялуу NAT үчүн максат түпкөрлөр боюнча порт бөлүп берет, жана чекиттен көз карашсыз, даректен көз караштуу, порттан көз караштуу кирүүчү сүздөөнү өзүнчө иштетет. `with_port_range` чагылдыруу порт мейкинин тарыткы же кеңейтип, катуу симметриялуу сценарийлерди түзүү үчүн колдонулат.

### Сессияны айдоо

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: бир жуп сессиянын жөнөтүү/алуусун жана таймерлерди алдыга жылдыруу.
- `drive_flow_li(world, flow_li, step)`: бир учурда бир нече `SimFlow` топун алдыга жылдыруу, бир шейко түйнөндү бөлүшүү.
- `run_pair(world, future_a, future_b, max_sim_dur)`: виртуалдык убакытта эки futureдi параллелдүү опрос менен иштетүү, тешик казуу жана башка асинхрондук процесстерге ылайык.

### Тешик казуу жана ретрансляция

`world.host(node_id)` `SimPunchHost`тү кайтарат, `mpath_punch::PunchHost`тү иштетет, чыныгы тешик казуу стратегияларын виртуалдык түйүндөрдө иштетет. `SimControlPair::new(world, ep_a, ep_b, one_way)` жайылуу кечигүүсү бар башкаруу каналдарын түзөт, бир эле учурда `ControlChannel` жана `PunchSignal`ди иштетет.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` каалаган каналда 4 байт `ChannelData` башкамасын кошуу, канал боюнча ретрансляция агымдарын бөлүшүү; `RelayQueue::push_drop_oldest` жана `PushOutcome` чектелген кезек жана ыргытуу стратегиясын берет, `ChannelDataHdr` башкама коддоо/чечүүнү иштетет.

### Пакеттерди кармоо жана жол

`PcapWriter` libpcap форматында жазат, Wireshark менен текшерүүгө ыңгайлуу; `SimPacketTrace` ар бир жөнөтүлгөн пакеттин түйүнүн, пакеттин түрүн, номерин жана узундугун жазып, чыгымдарды жана FEC салыштырмасын ырастоо үчүн колдонулат.

### Каатымдагы crate'тер

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：Текшерилип жаткан sans-I/O сессиясы.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Байланыш жана буфер абстракциялары.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT түрлөрүнүн аныктамалары.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Симуляцияланган хостто тешүү стратегиясын иштетүү.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Ошол эле сессиянын чыныгы иштөө чөйрөсүндөгү ишке ашырылышы.
