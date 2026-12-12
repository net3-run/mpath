# Детерминирана мрежа и NAT емулатор

`mpath-sim` позволява на мултипътните протоколи да работят изцяло в паметта: виртуален часовник напредва с дискретни събития, 9-състоянен NAT шлюз определя мапирането и филтрирането, а връзките прилагат зададени закъснения, загуби и ограничения на скоростта; един и същ код може за милисекунди да изпълни минути дълги WAN сценарии с напълно възпроизводим резултат.

Той не се привързва към реални мрежови карти и не зависи от асинхронно времево състояние. Чрез `SimWorld` излага възли, сокети, връзки и хостове за пробиване, които могат директно да се управляват от единични и регресионни тестове.

## Използване и интерфейси

```rust
//! Демонстрация на установяване на ръкъшейк и предаване на един поток в детерминирана виртуална мрежа.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Фиксирано семе прави загубите, треперенето и времевата последователност напълно възпроизводи.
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

  // Привързване на виртуален сокет и получаване на публичния адрес на сървъра.
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Напредване с по 2 ms виртуално време, докато и двете страни не завършат ръкъшейка.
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

  // Изпращане на поток и четене на отсрещната страна, финализиране с FIN.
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
  println!("На виртуално време {:?} получени {} байта", world.elapsed(), got.len());
  Ok(())
}
```

Пълният код е наличен в [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` създава клонируем дескриптор на света; една и съща семе и последователност от операции дават винаги същите резултати.

- `add_node` / `add_node_with_nat`: добавя възел и неговото NAT поведение, връща идентификатора на възела.
- `bind_socket` / `bind_socket_with_mtu`: привързва виртуален UDP или TCP сокет към възел.
- `node_pub_addr`: получава публичния адрес на възела след NAT мапиране.
- `set_node_profile` / `set_socket_profile`: заменя параметрите на връзката.
- `set_blackout` / `set_socket_blackout`: симулира прекъсване на връзката.
- `rebind_nat`: кара възела да смени публичния си IP адрес, за да се симулира роуминг.
- `node_stat`: прочита натрупаните стойности за изпратени и получени данни, загубени пакети и ECN.
- `now` / `elapsed` / `advance_by` / `step`: напредват с виртуалното време.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: захват на пакети и проследяване на заглавките по пакет.

### `LinkProfile`

Описва физическите и операторските характеристики на една еднопосочна връзка; стойностите по подразбиране задават чиста връзка със закъснение 20 ms:

- `prop_delay`, `jitter`: време за разпространение и равномерно треперене.
- `bw_bps`, `queue_byte_cap`: ограничаващата пропускателна способност на DropTail и максималният размер на опашката.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: еднотарифна или двутарифна жетонна кофа, с възможност за отхвърляне или ECN маркиране.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: независими загуби и пакетни загуби по модела Gilbert-Elliott.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: пренареждане и остри пикове на закъснението с тежък опашечен разпределение.
- `ack_compress_span`: обединяване на малки потвърждения.
- `blackout`, `block_udp`, `mtu`: прекъсване на връзката, блокиране само на UDP и черна дупка на пътния MTU.
- `codel_target`, `codel_interval`, `codel_ecn`: активно управление на опашките чрез CoDel.
- `tcp_rto`: време за изчакване преди повторно изпращане при загуба на сегмент по надежден TCP носител.

`SimLinkStat` обобщава изпратените и получените байтове и пакети във всяка посока, както и причините за загуби — случайни, от опашки, жетонни кофи, NAT, MTU, CoDel и черни дупки —, броя на ECN маркировките и повторните изпращания на TCP.

### `SimNat`

`SimNat` е шлюз с реално състояние, маршрутизиран според `NatType`: при конусен NAT поддържа мапиране, независимо от крайната точка, а при симетричен NAT присвоява портове според кортежа на целта и реализира съответно филтриране на входящия трафик — независимо от крайната точка, свързано с адреса или свързано с порта. `with_port_range` може да стесни или разшири диапазона от мапирани портове, за да се създаде строго симетричен сценарий.

### Управление на сесии

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: напредва с изпращането, получаването и таймерите на една двойка сесии.
- `drive_flow_li(world, flow_li, step)`: напредва едновременно с множество групи `SimFlow`, които споделят един и същ ограничаващ възел.
- `run_pair(world, future_a, future_b, max_sim_dur)`: паралелно извиква два future във виртуално време, подходящо за асинхронни процеси като пробиване.

### Пробиване и ретрансляция

`world.host(node_id)` връща `SimPunchHost`, който реализира `mpath_punch::PunchHost` и позволява на реални стратегии за пробиване да работят върху симулирани възли. `SimControlPair::new(world, ep_a, ep_b, one_way)` създава двойка контролни канали със зададено време за разпространение и реализира както `ControlChannel`, така и `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` добавя 4-байтово заглавие `ChannelData` към произволна връзка и мултиплексира ретранслирания трафик според канала; `RelayQueue::push_drop_oldest` и `PushOutcome` предоставят ограничена опашка и политика за отхвърляне, а `ChannelDataHdr` отговаря за кодирането и декодирането на заглавката.

### Захват на пакети и проследяване

`PcapWriter` може да записва в формат libpcap, което улеснява проверката с Wireshark; `SimPacketTrace` записва възела, типа на пакета, номера и размера на всеки изпратен пакет, за да се проверяват разходите и съотношението на FEC.

### Свързани crate

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): Изследваната сесия sans-I/O.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Абстракции за връзки и буфери.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): Дефиниции на типове NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): Изпълнение на стратегия за пробиване на NAT в симулиран хост.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): Реализация на същата сесия в реално време за изпълнение.
