# Rhwydwaith Ddeterministig a Chludydd NAT

Mae `mpath-sim` yn galluogi protocoliau llwybr lluosog i redeg mewn cof pur: mae cloc rhithwir yn symud digwyddiadau gwrthrychol ymlaen, mae gwialen NAT naw-statws yn penderfynu mapio a hidlo, a mae cysylltiadau yn gosod oedi, colli pecynnau a chyfyngu cyflymder yn ôl gosodiad. Gall yr un cod orffen senarios WAN lefel funudau mewn milieiliad, gyda chanlyniadau adfywioadwy.

Nid yw'n rhwymo cardyn rhwydwaith go iawn, ac nid yw'n dibynnu ar amserlen an-syncron; trwy `SimWorld` mae'n datgelu nodau, socedau, cysylltiadau a hostiau trwch-doriad, er mwyn i brofion uned a chasau ad-dro eu gyrru'n uniongyrchol.

## Defnydd a Rhyngwynebau

```rust
//! Dangosfa o gwblhau llawshafn a chreu llif mewn rhwydwaith rhithwir deterministig.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Mae had sefydlog yn gwneid colli pecynnau, ysgrytwad a sefniad yn hollol adfywioadwy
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

  // Rhwymo soced rhithwir a chael cyfeiriad cyhoeddus gweinyddwr
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Symud amser rhithwir 2 ms bob tro, nes bod llawshafn y ddwy ochr wedi cwblhau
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

  // Anfon llif a'i ddarllen ar y pen arall, yna gorffen gyda FIN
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
  println!("Amser rhithwir {:?} wedi derbyn {} beit", world.elapsed(), got.len());
  Ok(())
}
```

Gweler y cod cyflawn yn [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

Mae `SimWorld::new(seed)` yn creu dynnod byd a all gael ei gloi; mae'r un had a dilyniant gweithrediadau'n cynhyrchu'r un canlyniad.

- `add_node` / `add_node_with_nat`: ychwanegu nod a'i ymddwyniad NAT, gan ddychwelyd ID y nod.
- `bind_socket` / `bind_socket_with_mtu`: rhwymo soced UDP neu TCP rhithwir ar nod.
- `node_pub_addr`: cael cyfeiriad cyhoeddus y nod ar ôl mapio NAT.
- `set_node_profile` / `set_socket_profile`: disodli paramedrau cysylltiad.
- `set_blackout` / `set_socket_blackout`: efelychu torri cysylltiad.
- `rebind_nat`: gadael i nod newid ei IP cyhoeddus, gan gwrando ar senarios symud.
- `node_stat`: darllen cyfanswm anfon/derbyn, colli pecynnau a chyfrifion ECN.
- `now` / `elapsed` / `advance_by` / `step`: symud amser rhithwir ymlaen.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: capio pecynnau a llwybr pen bob pecyn.

### `LinkProfile`

Disgrifio nodweddion ffisegol a gweithredwr cysylltiad un cyfeiriad; mae'r gwerthoedd rhagosodol yn cysylltiad 20 ms glân:

- `prop_delay`, `jitter`: oedi gwasgariad a ysgrytwad cyfngoredig.
- `bw_bps`, `queue_byte_cap`: eangder penllin DropTail a chanterfyn ciw.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: phecyn tocynnau un cyfradd neu ddwy gyfradd, gall colli pecynnau neu farcio ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: colli pecynnau annibynnol a cholli pecynnau gwyrraidd Gilbert-Elliott.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: anhrefn a pherthinau oedi â thŷl trwm.
- `ack_compress_span`: cyfuno ACKau bach.
- `blackout`, `block_udp`, `mtu`: torri cysylltiad, blocio UDP yn unig, ddufwyn MTU llwybr.
- `codel_target`, `codel_interval`, `codel_ecn`: rheoli ciw weithredol CoDel.
- `tcp_rto`: aros ailddarparu ar ôl colli segment ar gludwr TCP dibynadwy.

Mae `SimLinkStat` yn crynhoi nifer y beiciau/pecynnau anfon/derbyn fesul cyfeiriad, yn ogystal â rhesymau colli pecynnau (hapus, ciw, phecyn tocynnau, NAT, MTU, CoDel, ddufwyn) a marcio ECN, cyfrifion ailddarparu TCP.

### `SimNat`

Mae `SimNat` yn gwialen statws go iawn sy'n llywio yn ôl `NatType`: ar gyfer NAT coneigol, mae'n cadw mapio annibynnol ar bwynt terfyn; ar gyfer NAT cymesur, mae'n neilltuo portiau yn ôl tuple targedol; ac mae'n gweithredu hidlo mewnbwn annibynnol ar bwynt terfyn, dibynnol ar gyfeiriad a dibynnol ar borth yn y drefn honno. Gall `with_port_range` gywasgu neu ymledu gofod portiau mapio, er creu senarios cymesrth caled.

### Gyrru Sesiynau

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: symud anfon/derbyn a thermomerau pâr o sesiynau ymlaen.
- `drive_flow_li(world, flow_li, step)`: symud nifer o grwpiau `SimFlow` ar yr un pryd, gan rannu'r un nod penllin.
- `run_pair(world, future_a, future_b, max_sim_dur)`: ymholi ddau `future` gyda'i gilydd ar amser rhithwir, addas ar gyfer llif gweithredu an-syncron fel trwch-doriad.

### Trwch-doriad a Chyfleudwyr

Mae `world.host(node_id)` yn dychwelyd `SimPunchHost`, sy'n gweithredu `mpath_punch::PunchHost`, gan alluogi strategaethau trwch-doriad go iawn i redeg ar nodau efelychedig. Mae `SimControlPair::new(world, ep_a, ep_b, one_way)` yn cynhyrchu pâr o sianeli rheoli ag oedi gwasgariad, gan weithredu `ControlChannel` a `PunchSignal` ar yr un pryd.

Mae `RelayLink::new(inner, relay_addr, peer_addr, channel)` yn ychwanegu pen 4 beit `ChannelData` i unrhyw gysylltiad, gan ailddefnyddio llif cyfleud wrth sianel; mae `RelayQueue::push_drop_oldest` a `PushOutcome` yn darparu ciw â chanranterfyn a strategaeth gaelodd, tra bod `ChannelDataHdr` yn gyfrifol am godio a dadgodi'r pen.

### Capio Pecynnau a Llwybrau

Gall `PcapWriter` ysgrifennu fformat libpcap, yn helpus ar gyfer archwilio gyda Wireshark; mae `SimPacketTrace` yn recordio nod, math pecyn, rhif dilyniant a hyd pob neges a anfonwyd, er cadarnhau costau a chynnydd FEC.

### Crate cysylltiedig

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：Y sesiwn sans-I/O dan brof.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Abstracsiynau cysylltiad a bufwr.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：Diffiniadau mathau NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Rhedeg strategaethau torri drwy NAT ar gwesteiwr efelychedig.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Gweithrediad yr un sesiwn ar y rhedegyn go iawn.
