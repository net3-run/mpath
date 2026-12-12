# Детерминистичка мрежа и NAT симулатор

`mpath-sim` омогућава покретање протокола са више путева искључиво у меморији: виртуелни сат напредује кроз дискретне догађаје, NAT гејтвеј са 9 стања одређује мапирање и филтрирање, а линкови према конфигурацији примењују кашњење, губитак пакета и ограничење брзине; исти код за милисекунде изврши сценарио WAN-а дужине неколико минута, уз репродуцибилне резултате.

Не везује се за стварне мрежне интерфејсе нити зависи од асинхроног времена извршавања; преко `SimWorld` излаже чворове, сокетове, линкове и хостове за пробивање, омогућавајући јединичним и регресионим тестовима да их директно покрећу.

## Коришћење и интерфејси

```rust
//! Пример који показује успостављање везе и пренос једног тока у детерминистичкој виртуелној мрежи.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Фиксна семена чине губитак пакета, тресење и синхронизацију потпуно репродуцибилним.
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

  // Везујте виртуелни сокет и добијте јавну адресу сервера.
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Напредујте виртуелно време по 2 ms све док обе стране не успоставе везу.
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

  // Пошаљите ток, прочитајте га на супротној страни и на крају завршите помоћу FIN-а.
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
  println!("Виртуелно време {:?}, примљено {} бајтова", world.elapsed(), got.len());
  Ok(())
}
```

Пун код је доступан на [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` креира клонирајућу ручицу света; исто семе и исти низ операција дају исте резултате.

- `add_node` / `add_node_with_nat`: додаје чвор и његово NAT понашање и враћа ID чвора.
- `bind_socket` / `bind_socket_with_mtu`: везује виртуелни UDP или TCP сокет на чвору.
- `node_pub_addr`: враћа јавну адресу чвора након NAT мапирања.
- `set_node_profile` / `set_socket_profile`: замењује параметре линка.
- `set_blackout` / `set_socket_blackout`: симулира прекид линка.
- `rebind_nat`: мења јавну IP адресу чвора, покривајући сценарије роаминга.
- `node_stat`: чита кумулативне бројеве пренетих и примљених података, губитка пакета и ECN ознака.
- `now` / `elapsed` / `advance_by` / `step`: напредује виртуелно време.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: снимање пакета и траг заглавља по пакету.

### `LinkProfile`

Описује физичке и оператерске карактеристике једносмерног линка; подразумеване вредности представљају чист линк са кашњењем од 20 ms:

- `prop_delay`, `jitter`: кашњење приликом преноса и равномерно тресење.
- `bw_bps`, `queue_byte_cap`: пропусни опсег уског грла са DropTail-ом и максимална величина реда.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: једностепени или двостепени багер са жетонима, који може да одбацује пакете или да их означава ECN-ом.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: независни губитак пакета и групни губитак према моделу Gilbert-Elliott.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: погрешан редослед, кашњење са тешким репом и његово кашњење.
- `ack_compress_span`: спајање малих ACK порука.
- `blackout`, `block_udp`, `mtu`: прекид линка, блокирање само UDP-а и црна рупа за путну MTU.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel активно управљање редом.
- `tcp_rto`: време чекања на поновни пренос након губитка сегмента преко поузданог TCP носача.

`SimLinkStat` обједињује број пренетих и примљених бајтова и пакета у сваком смеру, као и узроке губитка пакета — насумични, редни, багер са жетонима, NAT, MTU, CoDel и црне рупе — ECN ознаке и број TCP поновних преноса.

### `SimNat`

`SimNat` је гејтвеј са стварним стањем који рутира према `NatType`: за конусни NAT одржава мапирања независна од крајњих тачака, док за симетрични NAT додељује портове на основу корисничког пара одредишта, уз одговарајуће филтрирање долазних порука које зависи од крајњих тачака, адреса или портова. `with_port_range` може да сужава или шири распон мапираних портова ради стварања сценарија са строго симетричним мапирањем.

### Покретање сесија

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: напредује преносом и тајмерима једног пара сесија.
- `drive_flow_li(world, flow_li, step)`: истовремено покреће више група `SimFlow` које деле исти уски чвор.
- `run_pair(world, future_a, future_b, max_sim_dur)`: истовремено испитује два future-а у виртуелном времену, што је погодно за асинхроне поступке попут пробивања.

### Пробивање и релај

`world.host(node_id)` враћа `SimPunchHost`, који реализује `mpath_punch::PunchHost` и омогућава да стварне стратегије пробивања раде на симулираним чворовима. `SimControlPair::new(world, ep_a, ep_b, one_way)` генерише пар контролних канала са кашњењем приликом преноса, истовремено реализујући `ControlChannel` и `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` додаје 4 бајта заглавља `ChannelData` на било који линк и користи канале за мултиплексовање релај саобраћаја; `RelayQueue::push_drop_oldest` и `PushOutcome` обезбеђују ограничен ред и стратегију одбацивања, док `ChannelDataHdr` обавља кодирање и декодирање заглавља.

### Снимање пакета и трага

`PcapWriter` може да извози податке у libpcap формату ради прегледа у алату Wireshark; `SimPacketTrace` бележи чвор, тип пакета, редни број и дужину сваког послатог пакета, што служи за проверу трошкова и односа FEC-а.

### Повезани crate-ови

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：sans-I/O sesija koja se testira.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：apstrakcije veza i međuskladišta.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：definicije tipova NAT-a.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：izvršavanje strategije probijanja na simuliranom domaćinu.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：implementacija iste sesije u stvarnom runtime okruženju.
