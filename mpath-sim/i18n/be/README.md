# Дэтэрмінаваная сетка і эмулятар NAT

`mpath-sim` дазваляе запускаць пратаколы з некалькімі шляхамі выключна ў памяці: віртуальны гадзіннік прасоўвае дыскрэтныя падзеі, шлюз NAT з 9 станамі вызначае адлюстраванні і фільтрацыю, а каналы згодна з канфігурацыяй уводзяць затрымку, страту пакетаў і абмежаванне хуткасці. Адзін і той жа код здольны за мілісекунды завяршыць сцэнарый WAN працягласцю ў хвіліны, прычым вынікі застаюцца аднастайнымі.

Ён не прывязваецца да рэальных сеткавых карт і не залежыць ад асінхроннага рунтайму. Праз `SimWorld` ён адкрывае вузлы, сокеты, каналы і хосты для прабівання тунэляў, каб юніт-тэсты і рэгрэсійныя выпадкі маглі кіраваць імі непасрэдна.

## Вы

```rust
//! Дэманстрацыя завяршэння трымаўхавання і перадачы аднаго патоку ў дэтэрмінаванай віртуальнай сетцы.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Фіксаваная насенная велічыня робіць страту пакетаў, джытэр і часавую паслядоўнасць цалкам паўтаральнымі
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

  // Прымацоўваем віртуальны socket і атрымліваем публічны адрас сервера
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Кожны раз прасоўваем віртуальны час на 2 мс, пакуль абодва бакі не завяршаць трымаўхаванне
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

  // Адпраўляем адзін паток, чытаем яго на аддаленым баку і нарэшце завяршаем з FIN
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
  println!("Віртуальны час {:?} атрымана {} байтаў", world.elapsed(), got.len());
  Ok(())
}
```

Поўны код гл. у [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` стварае кланавальны дзяржальнік свету; аднолькавыя насенная велічыня і паслядоўнасць дзеянняў даюць аднолькавы вынік.

- `add_node` / `add_node_with_nat`: дадае вузел і паводзіны NAT, вяртаючы ID вузла.
- `bind_socket` / `bind_socket_with_mtu`: прымацоўвае да вузла віртуальны UDP- або TCP-socket.
- `node_pub_addr`: атрымлівае публічны адрас вузла пасля NAT-адлюстравання.
- `set_node_profile` / `set_socket_profile`: замяняе параметры канала.
- `set_blackout` / `set_socket_blackout`: эмулюе перапыненне канала.
- `rebind_nat`: прымушае вузел змяніць публічны IP, пакрывае сцэнарый раўмінгу.
- `node_stat`: здымае назапашаныя лічыльнікі адпраўленых і атрыманых пакетаў, страт і ECN.
- `now` / `elapsed` / `advance_by` / `step`: прасоўваюць віртуальны час.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: збіраюць пакеты і траекторыі загалоўкаў кожнага пакета.

### `LinkProfile`

Апісвае фізічныя і аператарскія характарыстыкі аднабаковага канала; значэнні па змаўчанні задаюць чысты канал з затрымкай 20 мс:

- `prop_delay`, `jitter`: затрымка распаўсюджвання і раўнамерны джытэр.
- `bw_bps`, `queue_byte_cap`: прапускная здольнасць вузкага месца DropTail і максімальны памер чаргі.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: адна- або двуххуткасны тэрмічны вядро, якое можа страчваць пакеты або пазначаць ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: незалежныя страты пакетаў і спарадзістыя страты Gilbert-Elliott.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: перастаноўка пакетаў і вострыя скачкі затрымкі цяжкахвостай размеркацыі.
- `ack_compress_span`: аб'ядноўвае невялікія ACK.
- `blackout`, `block_udp`, `mtu`: перапыненне канала, блакіроўка толькі UDP і чорная дзіра шляху MTU.
- `codel_target`, `codel_interval`, `codel_ecn`: актыўнае кіраванне чаргой CoDel.
- `tcp_rto`: час чакання паўторнай перадачы пасля страты сегмента ў надзейным TCP.

`SimLinkStat` абагульняе колькасць адпраўленых і атрыманых байтаў/пакетаў у кожным кірунку, а таксама прычыны страт — выпадковыя, звязаныя з чаргой, тэрмічным вядром, NAT, MTU, CoDel і чорнымі дзірамі, — разам з пазнакамі ECN і лічыльнікамі паўторных перадач TCP.

### `SimNat`

`SimNat` — гэта шлюз з рэальным станам, які маршрутызуе паводле `NatType`: для конуснага NAT падтрымлівае адлюстраванні, незалежныя ад канчатковых пунктаў; для сіметрычнага NAT прызначае парты паводле кортежа прызначэння і крыніцы, а таксама рэалізуе фільтрацыю ўваходных злучэнняў — незалежную ад канчатковых пунктаў, звязаную з адрасам і звязаную з партай. `with_port_range` можа звужаць або пашыраць прастору адлюстраваных портаў, каб ствараць сцэнарыі жорсткай сіметрыі.

### Кіраванне сеансамі

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: прасоўвае адпраўленне, атрыманне і таймеры пары сеансаў.
- `drive_flow_li(world, flow_li, step)`: адначасова прасоўвае некалькі груп `SimFlow`, якія дзеляць адзін і той жа вузел-вузкае месца.
- `run_pair(world, future_a, future_b, max_sim_dur)`: адначасова апытвае два future ў віртуальным часе; падыходзіць для асінхронных працэсаў, такіх як прабіванне NAT.

### Пробіванне NAT і рэлейная перадача

`world.host(node_id)` вяртае `SimPunchHost`, які рэалізуе `mpath_punch::PunchHost` і дазваляе запускаць рэальныя стратэгіі прабівання NAT на сімуляваных вузлах. `SimControlPair::new(world, ep_a, ep_b, one_way)` стварае пару каналаў кіравання з затрымкай распаўсюджвання, адначасова рэалізуючы `ControlChannel` і `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` дадае да любога канала 4-байтавы загаловак `ChannelData` і мультыплексуе рэлеевы трафік паводле каналаў; `RelayQueue::push_drop_oldest` і `PushOutcome` забяспечваюць чаргу з абмежаваным памерам і стратэгію адхілення, а `ChannelDataHdr` адказвае за кадаванне і дэкадаванне загалоўкаў.

### Збор пакетаў і траекторый

`PcapWriter` можа запісваць даныя ў фармаце libpcap для праверкі праз Wireshark; `SimPacketTrace` рэгіструе для кожнага адпраўленага паведамлення вузел, тып пакета, нумар і даўжыню, што дазваляе праверыць накладныя выдаткі і долю FEC.

### Сувязныя crate

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：Тэстуемая сесія sans-I/O.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Абстракцыя каналаў сувязі і буфераў.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：Вызначэнні тыпаў NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Выкананне стратэгіі прабівання NAT на эмуляваным хасце.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Рэалізацыя той жа сесіі ў рэальным асяроддзі выканання.
