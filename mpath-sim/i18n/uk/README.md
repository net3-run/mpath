# Детермінована мережа та емулятор NAT

`mpath-sim` запускає протоколи з кількома маршрутами суто в пам'яті: віртуальний годинник просунує дискретні події, 9-становий шлюз NAT визначає відображення та фільтрацію, канали згідно з конфігурацією накладають затримку, втрати пакетів і обмеження швидкості, а той самий код за мілісекунди відтворює сценарій WAN тривалістю у хвилини з відтворюваними результатами.

Він не прив'язаний до реальних мережевих адаптерів і не залежить від асинхронного середовища виконання. Через `SimWorld` він надає вузли, сокети, канали та хости для пробивання NAT, щоб модульні та регресійні тести могли керувати ними безпосередньо.

## Використання та інтерфейси

```rust
//! Демонструє встановлення з'єднання та передачу одного потоку в детермінованій віртуальній мережі.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Фіксоване зерно робить втрати пакетів, джитер і таймінг цілковито відтворюваними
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

  // Прив'язуємо віртуальний сокет і отримуємо публічну адресу сервера
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Кожного разу просунути віртуальний час на 2 мс, доки обидві сторони завершать встановлення з'єднання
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

  // Надсилаємо потік, читаємо на протилежному кінці й завершуємо з FIN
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
  println!("Віртуальний час {:?}: отримано {} байтів", world.elapsed(), got.len());
  Ok(())
}
```

Повний код див. у [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` створює клонується дескриптор середовища; однакове зерно та послідовність дій дають однаковий результат.

- `add_node` / `add_node_with_nat`: додає вузол і поведінку NAT, повертає ID вузла.
- `bind_socket` / `bind_socket_with_mtu`: прив'язує віртуальний UDP- або TCP-сокет до вузла.
- `node_pub_addr`: отримати публічну адресу вузла після відображення через NAT.
- `set_node_profile` / `set_socket_profile`: замінює параметри каналу.
- `set_blackout` / `set_socket_blackout`: імітує переривання каналу.
- `rebind_nat`: змушує вузол змінити публічну IP-адресу, відтворюючи сценарій роумінгу.
- `node_stat`: зчитує накопичені лічильники відправлених і отриманих даних, втрат пакетів та ECN.
- `now` / `elapsed` / `advance_by` / `step`: просунути віртуальний час.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: захоплення пакетів і трасування заголовків за пакетами.

### `LinkProfile`

Описує фізичні та операторські характеристики однобічного каналу; значення за замовчуванням відповідають чистому каналу із затримкою 20 мс:

- `prop_delay`, `jitter`: затримка поширення та рівномірний джитер.
- `bw_bps`, `queue_byte_cap`: пропускна здатність вузького місця DropTail і максимальний розмір черги.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: одношвидкісний або двошвидкісний жетонний кошик, здатний втрачати пакети або позначати ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: незалежні втрати пакетів і пакетні втрати за моделлю Gilbert-Elliott.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: переупорядкування та сплески затримок із важким хвостом.
- `ack_compress_span`: об'єднання малих ACK.
- `blackout`, `block_udp`, `mtu`: переривання каналу, блокування лише UDP і чорна діра path MTU.
- `codel_target`, `codel_interval`, `codel_ecn`: активне керування чергою CoDel.
- `tcp_rto`: час очікування повторної передачі після втрати сегмента надійного TCP.

`SimLinkStat` узагальнює кількість відправлених і отриманих байтів та пакетів у кожному напрямку, а також причини втрат — випадкові, через чергу, жетонний кошик, NAT, MTU, CoDel і чорну діру, — позначки ECN і кількість повторних передач TCP.

### `SimNat`

`SimNat` — це шлюз із реальним станом, що маршрутизує за `NatType`: для конічного NAT підтримує відображення, незалежне від кінцевої точки, а для симетричного NAT призначає порти за кортежем призначення, реалізуючи відповідно вхідну фільтрацію, незалежну від кінцевої точки, залежну від адреси та залежну від порту. `with_port_range` звужує або розширює діапазон портів відображення для створення сценаріїв із жорсткою симетрією.

### Керування сесіями

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: просунути відправлення, отримання та таймери пари сесій.
- `drive_flow_li(world, flow_li, step)`: одночасно просунути кілька груп `SimFlow`, що спільно використовують одне й те саме вузьке місце.
- `run_pair(world, future_a, future_b, max_sim_dur)`: паралельно опитувати два future у віртуальному часі, що підходить для асинхронних процесів, зокрема пробивання NAT.

### Пробивання NAT і ретрансляція

`world.host(node_id)` повертає `SimPunchHost`, який реалізує `mpath_punch::PunchHost` і дає змогу запускати реальні стратегії пробивання на симульованих вузлах. `SimControlPair::new(world, ep_a, ep_b, one_way)` створює пару каналів керування із затримкою поширення, реалізуючи водночас `ControlChannel` і `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` додає до будь-якого каналу 4-байтовий заголовок `ChannelData` і мультиплексує ретрансляційний трафік за каналами; `RelayQueue::push_drop_oldest` і `PushOutcome` забезпечують чергу з обмеженим розміром та стратегію відкидання, а `ChannelDataHdr` відповідає за кодування й декодування заголовків.

### Захоплення пакетів і трасування

`PcapWriter` може записувати дані у форматі libpcap для перевірки за допомогою Wireshark; `SimPacketTrace` фіксує вузол, тип пакета, порядковий номер і довжину кожного відправленого пакета, що дає змогу перевіряти накладні витрати та співвідношення FEC.

### Пов'язані crate

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：Сесія sans-I/O, що підлягає тестуванню.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Абстракції каналів зв'язку та буферів.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：Визначення типів NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Запуск стратегії пробивання NAT на емуляції хоста.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Реалізація тієї самої сесії на реальному середовищі виконання.
