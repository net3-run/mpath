# Детерминистичка мрежа и NAT симулатор

`mpath-sim` овозможува повеќепате протоколи да се извршуваат целосно во меморија: виртуелниот часовник напредува преку дискретни настани, NAT-рајтер со 9 состојби ги одредува пресликувањата и филтрирањето, а врските според конфигурацијата применуваат доцнење, губење пакети и ограничување на пропустот. Истиот код за милисекунди завршува WAN-сценарио што трае минути, при што резултатите се репродуцибилни.

Не се врзува за вистински мрежни картички ниту зависи од асинхрон рунтајм. Преку `SimWorld` ги изложува јазлите, сокетите, врските и хостот за пробивање, за да можат директно да се управуваат со нив од единични тестови и регресни тест-случаеви.

## Употреба и интерфејси

```rust
//! Демонстрација на завршување на ракувањето и пренос на еден тек во детерминистичка виртуелна мрежа.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Фиксното семе гарантира целосна репродуцибилност на губењето пакети, тресењето и временската рамнина.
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

  // Врзување виртуелен сокет и добивање на јавната адреса на серверот.
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Напредување по 2 ms виртуелно време сè додека двете страни не го завршат ракувањето.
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

  // Испраќање еден тек и читање на спротивната страна, со завршување преку FIN.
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
  println!("Виртуелно време {:?} примени {} бајти", world.elapsed(), got.len());
  Ok(())
}
```

Целосниот код е достапен на [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` создава клонирлив ракопис на светот; истите семе и низа операции даваат исти резултати.

- `add_node` / `add_node_with_nat`: додава јазол и негово NAT-понашање и враќа ID на јазолот.
- `bind_socket` / `bind_socket_with_mtu`: врзува виртуелен UDP или TCP сокет на јазолот.
- `node_pub_addr`: ја добива јавната адреса на јазолот по пресликувањето преку NAT.
- `set_node_profile` / `set_socket_profile`: ги заменува параметрите на врската.
- `set_blackout` / `set_socket_blackout`: симулира прекин на врската.
- `rebind_nat`: го менува јавниот IP на јазолот, со што се симулираат сценарија со роаминг.
- `node_stat`: ги чита вкупните бројки на испратени и примени пакети, загубени пакети и ECN-ознаки.
- `now` / `elapsed` / `advance_by` / `step`: го напредуваат виртуелното време.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: снимање пакети и трага од заглавјето на секој пакет.

### `LinkProfile`

Ги опишува физичките и операторските карактеристики на еднострана врска; стандардните вредности претставуваат чиста врска со доцнење од 20 ms:

- `prop_delay`, `jitter`: доцнење на ширењето и рамномерно тресење.
- `bw_bps`, `queue_byte_cap`: пропуст на тесното грло со DropTail и горна граница на редицата.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: еднобрзински или двобризински багер со жетони, со можност за губење пакети или поставување ECN ознака.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: независно губење пакети и групно губење според Gilbert-Elliott моделот.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: неуреден редослед и врвови на доцнењето со тешка опашка.
- `ack_compress_span`: обединување мали ACK-пакети.
- `blackout`, `block_udp`, `mtu`: прекин на врската, блокирање само на UDP и црна дупка на патната MTU.
- `codel_target`, `codel_interval`, `codel_ecn`: активно управување со редицата преку CoDel.
- `tcp_rto`: време на чекање за повторен пренос по губење сегмент на доверлив TCP-носач.

`SimLinkStat` ги обединува испратените и примени бајти/пакети во секоја насока, како и причините за губење пакети — случајно, редица, багер со жетони, NAT, MTU, CoDel, црна дупка —, ECN-ознаки и број на TCP-повторни преноси.

### `SimNat`

`SimNat` е вистински рајтер со состојба што рутира според `NatType`: за конусен NAT одржува пресликувања независни од крајната точка, за симетричен NAT доделува порти според корисничко-целна корисна мета, а имплементира влезно филтрирање — независно од крајната точка, поврзано со адресата или поврзано со портата. `with_port_range` може да го стесни или прошири опсегот на пресликуваните порти за создавање сценарија со строго симетричен NAT.

### Управување со сесии

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: го напредува преносот и тајмерите на еден пар сесии.
- `drive_flow_li(world, flow_li, step)`: истовремено ги напредува повеќе групи `SimFlow` што го делат истиот јазол со тесно грло.
- `run_pair(world, future_a, future_b, max_sim_dur)`: паралелно ги испрашува два future во виртуелно време, погодно за асинхрон процеси како пробивање.

### Пробивање и релеење

`world.host(node_id)` враќа `SimPunchHost`, кој ја имплементира `mpath_punch::PunchHost` и овозможува вистински стратегии за пробивање да се извршуваат на симулирани јазли. `SimControlPair::new(world, ep_a, ep_b, one_way)` создава пар контролирани канали со доцнење на ширењето, истовремено имплементирајќи ги `ControlChannel` и `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` додава 4-бајтно заглавје `ChannelData` на која било врска и го мултиплексира релеениот сообраќај според каналот; `RelayQueue::push_drop_oldest` и `PushOutcome` обезбедуваат ограничена редица и стратегија за отфрлање, `ChannelDataHdr` се грижи за кодирање и декодирање на заглавјето.

### Снимање пакети и траги

`PcapWriter` може да запишува во libpcap формат, што овозможува проверка со Wireshark; `SimPacketTrace` ја бележи страницата, типот на пакетот, редоследниот број и должината на секој испратен пакет, за да се потврдат трошоците и соодносот на FEC.

### Поврзани crate

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): sans-I/O сесија во тестирање.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Апстракција на врска и мемиња.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): Дефиниции за NAT типови.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): Извршување стратегии за пробивање дупки на симулиран домаќин.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): Имплементација на истата сесија на вистинска извршна средина.
