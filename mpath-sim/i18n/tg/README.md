# Тармоқи муайян ва симулятори NAT

`mpath-sim` ба протоколҳои чандроҳа имкон медиҳад, ки дар хотираи холис иҷро шаванд: соати виртуалӣ ҳодисаҳои дискретиро пеш мебарад, шлюзи NAT бо 9 ҳолат мапсозӣ ва филтркуниро муайян мекунад, пайвандҳо мувофиқи танзимот таъхир, гумшавии пакетҳо ва маҳдудияти суръатро татбиқ мекунанд. Ҳамин як рамз дар дохили миллисонияҳо сенарияи WAN-и давоми дақиқаҳоро иҷро мекунад ва натиҷаҳо такрорпазиранд.

Он ба кортҳои воқеии шабакавӣ вобаста нест ва аз муҳити иҷрои асинхронӣ истифода намекунад. Тавассути `SimWorld` гиреҳҳо, сокетҳо, пайвандҳо ва мизбони сӯрохкунии пайванд дастрас карда мешаванд, то тестҳои воҳидӣ ва ҳолатҳои регрессонӣ онҳоро мустақиман идора кунанд.

## Истифода ва интерфейс

```rust
//! Намунаи анҷом додани дастдиҳӣ ва интиқоли як ҷараён дар тармоқи виртуалии муайян.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Тухми собит гумшавии пакетҳо, лағзиш ва паҳлӯи вақтро комилан такрорпазир месозад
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

  // Сокети виртуалиро пайваст карда, суроғаи интернетии серверро ба даст меовард
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Ҳар дафъа вақти виртуалиро 2 ms пеш мебарад, то ҳар ду тараф дастдиҳиро анҷом диҳанд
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

  // Як ҷараёнро мефиристад ва дар тарафи муқобил мехонад, сипас бо FIN анҷом медеҳад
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
  println!("Дар вақти виртуалӣ {:?} {} байт гирифта шуд", world.elapsed(), got.len());
  Ok(())
}
```

Рамзи пурраро дар [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs) бинед.

### `SimWorld`

`SimWorld::new(seed)` дастаки ҷаҳонро, ки клон кардан мумкин аст, меофарад; тухми якхела ва силсилаи амалҳои якхела натиҷаҳои якхела медиҳанд.

- `add_node` / `add_node_with_nat`: гиреҳ ва рафтори NAT-ро илова карда, ID-и гиреҳро бармегардонад.
- `bind_socket` / `bind_socket_with_mtu`: дар гиреҳ сокети виртуалии UDP ё TCP-ро пайваст мекунад.
- `node_pub_addr`: суроғаи интернетии гиреҳро пас аз мапсозии NAT мегирад.
- `set_node_profile` / `set_socket_profile`: параметрҳои пайвандро иваз мекунад.
- `set_blackout` / `set_socket_blackout`: қатъи пайвандро моделсозӣ мекунад.
- `rebind_nat`: гиреҳро водор мекунад, ки IP-и интернетиро иваз кунад ва сенарияҳои роҳпаймоиро фаро гирад.
- `node_stat`: шумораҳои ҷамъшудаи фиристодаву гирифта, гумшуда ва ECN-ро мехонад.
- `now` / `elapsed` / `advance_by` / `step`: вақти виртуалиро пеш мебарад.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: сабти пакетҳо ва пайгирии сарлавҳаҳои ҳар як пакет.

### `LinkProfile`

`SimLink` хусусиятҳои физикӣ ва оператории як пайванди яксамтараро тавсиф мекунад; арзиши пешфарз як пайванди тозаи таъхираш 20 ms аст:

- `prop_delay`, `jitter`: таъхири паҳншавӣ ва лағзиши яксон.
- `bw_bps`, `queue_byte_cap`: андозаи бандвенти маҳдудкунандаи DropTail ва ҳадди болоии навбат.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: сӯрохии токени бо як суръат ё ду суръат, ки метавонад пакетҳоро партояд ё ECN гузорад.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: гумшавии мустақилонаи пакетҳо ва гумшавии дастаҷамъонаи Gilbert-Elliott.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: бетартибии пакетҳо ва авҷҳои таъхири думи вазнин.
- `ack_compress_span`: ACK-ҳои хурдро муттаҳид мекунад.
- `blackout`, `block_udp`, `mtu`: қатъи пайванд, танҳо блоки кардани UDP ва сӯрохии сиёҳи MTU-и роҳ.
- `codel_target`, `codel_interval`, `codel_ecn`: идоракунии фаъоли навбати CoDel.
- `tcp_rto`: вақти интизори такрорӣ пас аз гумшавии пораи TCP-и боэътимод.

`SimLinkStat` шумораи байтҳо ва пакетҳои фиристодаву гирифташударо дар ҳар самт, инчунин сабабҳои гумшавии пакетҳо аз рӯйи омили тасодуфӣ, навбат, сӯрохии токени, NAT, MTU, CoDel ва сӯрохии сиёҳ, ҳамчунин нишонаҳои ECN ва шумораи такрорҳои TCP-ро ҷамъбаст мекунад.

### `SimNat`

`SimNat` шлюзи воқеии ҳолатист, ки мувофиқи `NatType` роҳнамоӣ мекунад: барои NAT-и конусӣ мапсозии аз нуқтаи анҷом мустақилонаро нигоҳ медорад, барои NAT-и симметрӣ бо истифода аз tuple-и мақсад порт тақсим мекунад ва мувофиқан филтрҳои воридшавандаи аз нуқтаи анҷом мустақил, аз суроға вобаста ва аз порт вобастаро амалӣ месозад. `with_port_range` фазои портҳои мапсозиро танг ё васеъ карда, барои эҷоди ҳолатҳои симметрии сахт истифода мешавад.

### Идоракунии нишастҳо

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: паёмҳои фиристодаву гирифташуда ва таймерҳои як ҷуфти нишастро пеш мебарад.
- `drive_flow_li(world, flow_li, step)`: якбора чанд гурӯҳи `SimFlow`-ро пеш мебарад, ки як гиреҳи маҳдудкунандаро муштарак истифода мебаранд.
- `run_pair(world, future_a, future_b, max_sim_dur)`: дар вақти виртуалӣ ду future-ро ҳамзамон пайваста санҷида мебарояд ва барои равандҳои асинхронӣ, аз қабили сӯрохкунии пайванд, мувофиқ аст.

### Сӯрохкунии пайванд ва ретранслятсия

`world.host(node_id)` `SimPunchHost`-ро бармегардонад, ки `mpath_punch::PunchHost`-ро амалӣ мекунад ва ба стратегияҳои воқеии сӯрохкунии пайванд имкон медиҳад, ки дар гиреҳҳои симулятсияшуда иҷро шаванд. `SimControlPair::new(world, ep_a, ep_b, one_way)` як ҷуфти канали назоратиро бо таъхири паҳншавӣ меофарад ва ҳамзамон `ControlChannel` ва `PunchSignal`-ро амалӣ мекунад.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` ба ҳар пайванд сарлавҳаи 4-байтаи `ChannelData`-ро илова карда, трафики ретранслятсиониро мувофиқи канал муштарак мекунад; `RelayQueue::push_drop_oldest` ва `PushOutcome` навбати дорои ҳад ва стратегияи партофтро фароҳам меоранд, `ChannelDataHdr` бошад, рамзгузорӣ ва рамзкушоии сарлавҳаро анҷом медиҳад.

### Сабти пакетҳо ва пайгирӣ

`PcapWriter` метавонад маълумотро дар формати libpcap нависад, ки барои санҷиш бо Wireshark мусоидат мекунад; `SimPacketTrace` гиреҳ, навъи пакет, рақами пайдарпай ва дарозии ҳар паёми фиристодашударо сабт мекунад, то хароҷот ва таносуби FEC-ро санҷад.

### Crate-ҳои дахлдор

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：Сессияи sans-I/O-и таҳти санҷиш.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Абстраксияи пайваст ва буфер.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：Таърифи навъҳои NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Иҷрои стратегияи «punch» дар мизбони симулятсияшуда.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Иҷрои ҳамон сессия дар муҳити иҷроии воқеӣ.
