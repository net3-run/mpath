# Детерминатив челтәр һәм NAT симуляторы

`mpath-sim` күп юнәлешле протоколларны тулысынча хәтер эчендә эшләтә: виртуаль сәгать дискрет вакыйгаларны алга этәрә, 9 халәтле NAT шлюзы маплауларны һәм фильтрлауны билгели, ә бәйләнешләр көйләү буенча тоткарлык, пакет югалту һәм тизлек чикләве куллана. Бер үк код минутларга сузылган WAN сценарийларын миллисекундлар эчендә эшләтеп чыгарырга һәм кабатлана торган нәтиҗәләр алырга мөмкинлек бирә.

Ул чын челтәр карталарына бәйләнми һәм асинхрон эш вакытына таянмый; `SimWorld` аша төеннәрне, сокетларны, бәйләнешләрне һәм туннеллау хостларын тәкъдим итеп, берәмлек һәм регрессия сынау очракларын турыдан-туры идарә итәргә мөмкинлек бирә.

## Куллану һәм интерфейслар

```rust
//! Детерминатив виртуаль челтәрдә кул селтәшүен тәмамлап, бер агымны тапшыру мисалы.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Бир үк башлангыч кыйммәт (seed) пакетлар югалту, җибәрү-алу дигәрлеген һәм вакыт тәртибен тулысынча кабатларга мөмкин итә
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

  // Виртуаль socketны бәйләү һәм серверның публик IP-адресын алу
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Һәр адымда виртуаль вакытны 2 ms-ка этәрү, ике як та кул селтәшүне тәмамлаганчы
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

  // Бер агым җибәрү һәм каршы якта уку, ахырда FIN белән тәмамлау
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
  println!("Виртуаль вакыт {:?} — {} байт алынды", world.elapsed(), got.len());
  Ok(())
}
```

Тулы код [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs) файлыннан карарга була.

### `SimWorld`

`SimWorld::new(seed)` клонлап булган дөнья тоткычын булдыра; бер үк башлангыч кыйммәт һәм гамәлләр эзлеклелеге бер үк нәтиҗәне бирә.

- `add_node` / `add_node_with_nat`: төенне һәм аның NAT-тәртибен өстәү, төен ID-сын кайтару.
- `bind_socket` / `bind_socket_with_mtu`: төендә виртуаль UDP яки TCP socketны бәйләү.
- `node_pub_addr`: төеннең NAT аша мапланган публик адресын алу.
- `set_node_profile` / `set_socket_profile`: канал параметрларын алмаштыру.
- `set_blackout` / `set_socket_blackout`: канал өзелешен симуляцияләү.
- `rebind_nat`: төеннең публик IP-адресын алыштыру, роуминг сценарийларын каплый.
- `node_stat`: җыелган җибәрү-алу күләмен, пакетлар югалтуны һәм ECN санаучыларын уку.
- `now` / `elapsed` / `advance_by` / `step`: виртуаль вакытны алга этәрү.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: пакетларны тотып алу һәм һәр пакет башының юлын теркәү.

### `LinkProfile`

Бер яклы каналның физик һәм оператор үзенчәлекләрен тасвирлый; стандарт кыйммәтләр — 20 ms чиста канал:

- `prop_delay`, `jitter`: таралу тоткарлыгы һәм тигез джиттер.
- `bw_bps`, `queue_byte_cap`: DropTail чикләүче каналның үткәрүчәнлеге һәм чират күләме өсте.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: бер яки ике тизлекле токен чиләге; пакетларны юкка чыгару яки ECN билгесен куя ала.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: бәйсез пакетлар югалту һәм Gilbert-Elliott буенча бәрәңге пакетлар югалту.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: тәртипсезлек һәм авыр койрыклы тоткарлык очкыны.
- `ack_compress_span`: кечкенә ACK-ларны берләштерү.
- `blackout`, `block_udp`, `mtu`: канал өзелеше, UDP-ны гына блоклау, юл MTU кара тишеге.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel актив чират белән идарә итү.
- `tcp_rto`: ышанычлы TCP йөкләмәсе сегмент югалтуыннан соң яңадан җибәрүне көтү вакыты.

`SimLinkStat` һәр юнәлештә җибәрелгән һәм алынган байтлар/пакетлар санын, шулай ук очраклы югалту, чират, токен чиләге, NAT, MTU, CoDel, кара тишек һ.б. сәбәпләр буенча пакетлар югалту сәбәпләрен, ECN билгеләрен һәм TCP яңадан җибәрү санаучыларын гомумиләштерә.

### `SimNat`

`SimNat` — `NatType` буенча юнәлтүче чын халәтле шлюз: конуслы NAT өчен чеканодтан бәйсез мапларны саклый, симметрик NAT өчен максат төгәлләре буенча портлар бүлеп бирә һәм керүче трафикны чеканодтан бәйсез, адреска бәйле һәм портка бәйле рәвештә фильтрлый. `with_port_range` маплау портлары диапазоннәрен тарайта яки киңәйтә ала, бу катгый симметрик сценарийлар булдыру өчен кулланыла.

### Сессияләрне йөртү

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: сессияләр парының җибәрү-алуын һәм таймерларын алга этәрү.
- `drive_flow_li(world, flow_li, step)`: бер үк чикләүче төенне уртак кулланган берничә `SimFlow` төркемен берьюлы алга этәрү.
- `run_pair(world, future_a, future_b, max_sim_dur)`: виртуаль вакыт эчендә ике future-ны берьюлы сораштыру; туннель ачу кебек асинхрон процесслар өчен кулай.

### Туннель ачу һәм ретрансляция

`world.host(node_id)` `SimPunchHost` объектын кайтара һәм `mpath_punch::PunchHost` интерфейсын гамәлгә ашыра, шулай итеп чын туннель ачу стратегияләрен симуляцияләнгән төендә эшләтә. `SimControlPair::new(world, ep_a, ep_b, one_way)` таралу тоткарлыгы булган контроль каналлар парын булдыра һәм берьюлы `ControlChannel` белән `PunchSignal` интерфейсларын гамәлгә ашыра.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` теләсә кайсы каналга 4 байтлы `ChannelData` башын өсти һәм канал буенча ретрансляцияләнә торган трафикны мультиплекслый; `RelayQueue::push_drop_oldest` һәм `PushOutcome` чикләнгән чират белән иң иске пакетларны юкка чыгару стратегиясен тәкъдим итә, ә `ChannelDataHdr` баш кодын кодлау һәм декодлау өчен җаваплы.

### Пакетларны тотып алу һәм юлларны теркәү

`PcapWriter` libpcap форматында файл яза ала, бу Wireshark ярдәмендә тикшерүне җиңеләйтә; `SimPacketTrace` җибәрелгән һәр пакетның төенен, пакет төрен, тәртип номерын һәм озынлыгын терки, бу раслау чыгымнарын һәм FEC өлешен исәпләү өчен кулланыла.

### Бәйле crate-лар

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：Тикшерелә торган sans-I/O утырышы。
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Сылтаныш һәм буфер абстракцияләре。
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT төрләре билгеләмәләре。
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Эмуляцияләнгән хуҗа системасында тишек ачу стратегиясен эшләтү。
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Бер үк утырышның чын эшләү мохитендәге гамәлгә ашырылышы。
