# Imothar lìonra dealamhach is NAT

Leigeas `mpath-sim` pròtacal iomairt mhòrag a ruith ann an cuimhne glan: bheir cloc fhiosrach air adhart tachartasan sgaoilte, nì geata NAT le 9 stàit co-dhùnadh mu mhapad is sruthadh, cuiridh ceanglaichean dàil, call pacaid is cuingeachadh astair a rèir suidheachadh, is faodaidh an aon chòd seusan WAN mionaid a chur gu crìch ann an miliseakanandan le toradh ath-aithriseach.

Cha cheangail e ri card lìonra fìor, is chan eil e an urra ri runtime asynchrainean; bidh e a' nochdadh nochan, socket, ceanglaichean is òstach punch tro `SimWorld`, airson casg aonad is cùisean ath-thilleadh a stiùir gu dìreach.

## Cleachdadh is Eanchaigh

```rust
//! Seasamh a seallas grrèim làimhe a chrìochnachadh is sruth a ghluasad ann an lìonra fhiosrach dealamhach.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Cìs stèidhichte a dh'fhaodas call pacaid, jaggas is ùine a dhèanamh gu tur ath-aithriseach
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

  // Ceangail socket fhiosrach, is faigh seòladh poblach taobh an uachdarraiche
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Adhart 2 ms ùine fhiosrach gach tur, gus am bi grrèim làimhe nan dà phàrtaigheir air a chrìochnachadh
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

  // Cuir sruth is leugh e aig an taobh eile, agus crìochnaich e le FIN aig an deidhinn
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
  println!("Ùine fhiosrach {:?} - fhaigh {} bytean", world.elapsed(), got.len());
  Ok(())
}
```

Faodaidh tu an còd slàn fhaicinn aig [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

Cruthaicheas `SimWorld::new(seed)` clachair saoghail a dh'fhaodas a dhùblachadh; bidh an aon chìs is an aon òrdugh gnìomhan a' toirt an aon toradh.

- `add_node` / `add_node_with_nat`: Cuir a-steach nod is cùrsa NAT, a' tilleadh ID a' nòid.
- `bind_socket` / `bind_socket_with_mtu`: Ceangail socket UDP no TCP fhiosrach aig a' nod.
- `node_pub_addr`: Gabh seòladh poblach a' nòid às deidh mapadh NAT.
- `set_node_profile` / `set_socket_profile`: Cuir an àite paramadair a' cheangail.
- `set_blackout` / `set_socket_blackout`: Mimig idir-earrant ceangail.
- `rebind_nat`: Leagail an IP poblach aig a' nod, a' còmhdach cùisean siubhail.
- `node_stat`: Leugh àireamhachadh cumail a-steach is a-mach, call pacaid, is àireamhachan ECN.
- `now` / `elapsed` / `advance_by` / `step`: Adhart ùine fhiosrach.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: Glacadh pacaid is slighe-cinn gach pacaid.

### `LinkProfile`

A' mìneachadh feartan fiosaigeach is ùghair aig ceangal aon-thaobhach, 's e ceangal glan 20 ms an luach stèidhichte:

- `prop_delay`, `jitter`: Dàil sgaoilidh is jaggas aontach.
- `bw_bps`, `queue_byte_cap`: Leud-ban DropTail is ceàrd an còig.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: Brichean comharra aon-astar no dà-astar, le call pacaid no comharrachadh ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: Call pacaid neo-eisimeileach is call pacaid sgòthach Gilbert-Elliott.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: Tòimhsearriachd is spic dhàil troma-thòim.
- `ack_compress_span`: Còmhdach ACK beaga.
- `blackout`, `block_udp`, `mtu`: Briseadh ceangail, bacadh UDP a-mhàin, dubh-chumhaigh MTU slighe.
- `codel_target`, `codel_interval`, `codel_ecn`: Stèidseachadh còig gnìomhach CoDel.
- `tcp_rto`: Fàill re-tarrgaidh às deidh dreach TCP earbsach pacaid a chall.

`SimLinkStat` a' cruinneachadh àireamhan bytean/pacaid a chur is a leugh gach taobh, an co-dhiù adhbhran call pacaid mar air thuaiream, còig, brichean comharra, NAT, MTU, CoDel, dubh-chumhaigh, msaa, is comharran ECN is àireamhachan re-tarrgaidh TCP.

### `SimNat`

`SimNat` 's e geata staid fìor a th' ann a leanas `NatType`: airson NAT conas, cumaidh e mapadh neo-eisimeileach bho phuing-tùis; airson NAT simetreach, gheibh e puirt a rèir tuple targaid; agus bidh e a' cur an cèill sruthadh a-steach neo-eisimeileach bho phuing-tùis, co-cheangailte ris an seòladh, is co-cheangailte ris a' phort fa leth. Faodaidh `with_port_range` an spàs puirt mapaidh a dh'fhosgladh no a dh'fhosgladh, airson cùisean simetreach teann a chruthachadh.

### Stèidheachadh seiseanan

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: Adhart send is leugh seisean-pàir agus timers.
- `drive_flow_li(world, flow_li, step)`: Adhart iomairt mhòrag `SimFlow` aig an aon àm, le aon nòd sgòthan co-roinnte.
- `run_pair(world, future_a, future_b, max_sim_dur)`: Poll dual future gu co-bhuallach ann an ùine fhiosrach, freagarrach airson pròiseasan asynchrainean leithid punch.

### Punch is Relay

`world.host(node_id)` a' tilleadh `SimPunchHost`, a' cur an cèill `mpath_punch::PunchHost`, a' leigeil le ùghdarrachd punch fìor a ruith air nòid sim. `SimControlPair::new(world, ep_a, ep_b, one_way)` a' cruthachadh pàir de sheanalan smachd le dàil sgaoilidh, a' cur an cèill `ControlChannel` is `PunchSignal` aig an aon àm.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` a' cur cinn 4-byt `ChannelData` air ceangal sam bith, a' roinn an trafas relay a rèir an t-seanail; `RelayQueue::push_drop_oldest` is `PushOutcome` a' toirt còig riaghladh is poileasaidh call, `ChannelDataHdr` a' deichead is a' codach an chinn.

### Glacadh pacaid is slighean

Faodaidh `PcapWriter` a sgrìobhadh ann an cruth libpcap, furasta le Wireshark; `SimPacketTrace` a' clàradh nòid, seòrsa pacaid, àireamh is faid gach seata a chaidh a chur, airson dearbhadh còmhdach is co-mheas FEC.

### Crait co-cheangailte

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：An t-suidheachadh sans-I/O a thathar a' deuchainn.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Abstrachaidhean ceangail is bhùfair.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：Mìneachaidhean seòrsaichean NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Ruith ro-innleachdan bualadh-tùis air an t-òstair mhìneachail.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Coileanadh an t-aon t-suidheachaidh air an t-ruith-lùib fìor.
