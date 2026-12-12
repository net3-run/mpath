# بەلگىلىك تور ۋە NAT تەقلىدلىگۈچىسى

`mpath-sim` كۆپ يوللۇق پروتوكوللارنى پۈتۈنلەي ئىچكى ساقلىغۇچتا يۈرگۈزىدۇ: ۋيرتۇئال سائەت ئايرىم ۋەقەلەرنى ئالغا سۈرىدۇ، 9 ھالەتلىك NAT شىۋەتچىسى ماسلاشتۇرۇش ۋە سۈزۈشنى بەلگىلەيدۇ، تور يولى بولسا تەڭشەك بويىچە كېچىكىش، باكەت يوقىتىش ۋە سۈرئەت چەكلىمىسىنى يارىتىدۇ؛ ئوخشاش كود بىلەن مىنۇتلۇق WAN مەنزىرىسىنى مىللىسېكۇنت ئىچىدە تاماملاپ، نەتىجىنى قايتا ھاسىل قىلىشقا بولىدۇ.

ئۇ ھەقىقىي تور كارتىسىغا باغلانمايدۇ ھەمدە ئاسىنخرون يۈرۈش مۇھىتىغا تايانمايدۇ؛ `SimWorld` ئارقىلىق تۈگۈن، socket، تور يولى ۋە تۇرۇبا تېشىش مېزبانىنى ئاشكارىلاپ، بىرلىك سىناق ۋە قايتا سىناق ئەندىزىلىرىنىڭ بىۋاسىتە يۈرۈتۈلۈشىگە شارائىت يارىتىدۇ.

## ئىشلىتىش ۋە ئارايۈز

```rust
//! بەلگىلىك ۋيرتۇئال توردا قول پۇتلاشتۇرۇشنى تاماملاپ، بىر ئېقىم يوللاشنى كۆرسىتىدۇ.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // مۇقىم توغرا تاللىغۇچ باكەت يوقىتىش، تىترەش ۋە ۋاقىت تەرتىپىنى پۈتۈنلەي قايتا ھاسىل قىلىشقا بولىدىغان قىلىدۇ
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

  // ۋيرتۇئال socket نى باغلاپ، مۇلازىمەتچى تەرەپنىڭ ئاممىۋى IP ئادرېسىنى ئالىدۇ
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // ھەر قېتىم ۋيرتۇئال ۋاقىتنى 2 ms ئالغا سۈرۈپ، ئىككى تەرەپ قول پۇتلاشتۇرۇشنى تاماملىغۇچە داۋاملاشتۇرىدۇ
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

  // بىر ئېقىم يوللاپ، قارشى تەرەپتە ئوقۇيدۇ، ئاخىرىدا FIN بىلەن تۈگەيدۇ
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
  println!("ۋيرتۇئال ۋاقىت {:?} دا {} بايت قوبۇل قىلىندى", world.elapsed(), got.len());
  Ok(())
}
```

تولۇق كودنى [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs) دىن كۆرۈڭ.

### `SimWorld`

`SimWorld::new(seed)` كۆچۈرۈشكە بولىدىغان دۇنيا قول تۇتقىسىنى يارىتىدۇ؛ ئوخشاش توغرا تاللىغۇچ ۋە مەشغۇلات تەرتىپى ئوخشاش نەتىجىنى ھاسىل قىلىدۇ.

- `add_node` / `add_node_with_nat`：تۈگۈن ۋە NAT ھەرىكىتىنى قوشۇپ، تۈگۈن ID سىنى قايتۇرىدۇ.
- `bind_socket` / `bind_socket_with_mtu`：تۈگۈن ۋيرتۇئال UDP ياكى TCP socket نى باغلايدۇ.
- `node_pub_addr`：تۈگۈننىڭ NAT ئارقىلىق ماسلاشتۇرۇلغان ئاممىۋى IP ئادرېسىنى ئالىدۇ.
- `set_node_profile` / `set_socket_profile`：تور يولى پارامېتىرلىرىنى ئالماشتۇرىدۇ.
- `set_blackout` / `set_socket_blackout`：تور يولىنىڭ ئۈزۈلۈشىنى تەقلىد قىلىدۇ.
- `rebind_nat`：تۈگۈننىڭ ئاممىۋى IP سىنى ئالماشتۇرۇپ، سەييارە ھەرىكەت مەنزىرىسىنى قاپلايدۇ.
- `node_stat`：جەمئىي يوللانغان-قوبۇل قىلغان سان، باكەت يوقىتىش ۋە ECN ساناقلىرىنى ئوقۇيدۇ.
- `now` / `elapsed` / `advance_by` / `step`：ۋيرتۇئال ۋاقىتنى ئالغا سۈرىدۇ.
- `enable_pcap` / `take_pcap`، `enable_trace` / `take_trace`：باكەت تۇتۇش ۋە ھەر بىر باكەت باش سۆزىنىڭ يول يېرىزىنى يازىدۇ.

### `LinkProfile`

بىر تەرەپلىمە تور يولىنىڭ فىزىكىلىق ۋە ئوپېراتور خۇسۇسىيەتلىرىنى تەسۋىرلەيدۇ؛ كۆڭۈلدىكى قىممەت 20 ms لىق ساپ تور يولىدۇر:

- `prop_delay`، `jitter`：تارقىلىش كېچىكىشى ۋە تەكشى تىترەش.
- `bw_bps`، `queue_byte_cap`：DropTail توسالغۇسىنىڭ كەڭلىك دائىرىسى ۋە قاتار چەكلىمىسى.
- `policer_bps`، `policer_burst_byte`، `policer_peak_bps`، `policer_peak_burst_byte`، `policer_ecn`：بىر سۈرئەتلىك ياكى ئىككى سۈرئەتلىك توك تومۇرى؛ باكەت يوقىتىش ياكى ECN بەلگىسى قويۇشقا بولىدۇ.
- `loss_ppm`، `ge_enter_ppm`، `ge_stay_ppm`：مۇستەقىل باكەت يوقىتىش ۋە Gilbert-Elliott توپ-توپ باكەت يوقىتىشى.
- `reorder_ppm`، `reorder_delay`، `heavy_tail_ppm`، `heavy_tail_delay`：تەرتىپ ئالماشتۇرۇش ۋە ئېغىر قۇيرۇقلۇق ۋاقىت كېچىكىشىنىڭ چوققا قىممەتلىرى.
- `ack_compress_span`：كىچىك ACK لارنى بىرلەشتۈرىدۇ.
- `blackout`، `block_udp`، `mtu`：تور يولىنى ئۈزۈش، پەقەت UDP نى توسۇش ۋە يول MTU قارا ئۆڭكۈرى.
- `codel_target`، `codel_interval`، `codel_ecn`：CoDel ئاكتىپ قاتار باشقۇرۇشى.
- `tcp_rto`：ئىشەنچلىك TCP توشۇغۇچىسىدا باكەت يوقالغاندىن كېيىن قايتا يوللاشنى كۈتۈش ۋاقتى.

`SimLinkStat` ھەر بىر يۆنىلىشتە يوللانغان-قوبۇل قىلغان بايت ۋە باكەت سانىنى، شۇنداقلا تاسادىپىي، قاتار، توك تومۇرى، NAT، MTU، CoDel ۋە قارا ئۆڭكۈر قاتارلىق سەۋەبلەرگە ئاساسەن يوقىتىلغان باكەتلەرنى، ECN بەلگىسى ۋە TCP قايتا يوللاش سانىنى جەمئىيلايدۇ.

### `SimNat`

`SimNat` بولسا `NatType` بويىچە يوللايدىغان ھەقىقىي ھالەت شىۋەتچىسىدۇر: قونۇس شەكىللىك NAT ئۈچۈن تەرەپكە باغلىق بولمىغان ماسلاشتۇرۇشنى ساقلايدۇ، سىممېترىك NAT ئۈچۈن مەقسەت تۈركۈمىگە ئاساسەن پورت تەقسىملەيدۇ ھەمدە ئايرىم-ئايرىم ھالدا تەرەپكە باغلىق بولمىغان، ئادرېسقا باغلىق ۋە پورتنىڭ ئۆزىگە باغلىق كىرىش سۈزۈشىنى ئەمەلگە ئاشۇرىدۇ. `with_port_range` ماسلاشتۇرۇلغان پورت دائىرىسىنى تار ياكى كەڭ قىلىپ، قاتتىق سىممېترىك مەنزىرە يارىتىشقا بولىدۇ.

### سېسسىيەنى يۈرۈتۈش

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`：بىر جۈپ سېسسىيەنىڭ يوللاش-قوبۇل قىلىشى ۋە ۋاقىت ئۆلچىگۈچلىرىنى ئالغا سۈرىدۇ.
- `drive_flow_li(world, flow_li, step)`：بىرلا توسالغۇ تۈگۈنىنى ئورتاق ئىشلىتىدىغان كۆپ `SimFlow` نى بىرلا ۋاقىتتا ئالغا سۈرىدۇ.
- `run_pair(world, future_a, future_b, max_sim_dur)`：ۋيرتۇئال ۋاقىتتا ئىككى future نى تەڭ سوراپ تۇرىدۇ ۋە تۇرۇبا تېشىش قاتارلىق ئاسىنخرون جەريانلارغا ماس كېلىدۇ.

### تۇرۇبا تېشىش ۋە ۋاسىتىچى

`world.host(node_id)` `SimPunchHost` نى قايتۇرىدۇ؛ ئۇ `mpath_punch::PunchHost` نى ئەمەلگە ئاشۇرۇپ، ھەقىقىي تۇرۇبا تېشىش ئىستراتېگىيەسىنىڭ تەقلىدىي تۈگۈنلەردە يۈرۈلۈشىگە شارائىت يارىتىدۇ. `SimControlPair::new(world, ep_a, ep_b, one_way)` تارقىلىش كېچىكىشى بار بىر جۈپ كونترول قانىلىنى يارىتىدۇ ھەمدە `ControlChannel` بىلەن `PunchSignal` نى بىرلا ۋاقىتتا ئەمەلگە ئاشۇرىدۇ.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` ھەر قانداق تور يولىغا 4 بايتلىق `ChannelData` باش سۆزى قوشۇپ، قانىل ئارقىلىق ۋاسىتىچى قاتنىشىنى كۆپەيتىدۇ؛ `RelayQueue::push_drop_oldest` ۋە `PushOutcome` چەكلىك قاتار ۋە تاشلىۋېتىش ئىستراتېگىيەسىنى تەمىنلەيدۇ، `ChannelDataHdr` بولسا باش سۆزنىڭ كودلاش-كود يېشىش خىزمىتىنى ئۈستىگە ئالىدۇ.

### باكەت تۇتۇش ۋە يول يېرىزى

`PcapWriter` libpcap فورماتىدا يازالايدۇ، بۇ Wireshark ئارقىلىق تەكشۈرۈشكە قولايلىق؛ `SimPacketTrace` يوللانغان ھەر بىر مەلۇماتنىڭ تۈگۈنى، باكەت تۈرى، نومۇرى ۋە ئۇزۇنلۇقىنى خاتىرىلەپ، تەكشۈرۈش تەننەرخى ۋە FEC نىسبىتىنى دەلىللىشىشكە ياردام بېرىدۇ.

### مۇناسىۋەتلىك crate لار

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：سىناق قىلىنىدىغان sans-I/O سېسىيونى.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：ئۇلىنىش ۋە بۇففېر ئابستراكتسىيەسى.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT تىپىنىڭ ئېنىقلىمىسى.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：تەقلىدىي قوناق ماشىنىدا تونېل ئېچىش ئىستراتېگىيەسىنى ئىجرا قىلىش.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：ئوخشاش سېسىيوننىڭ ھەقىقىي ئىجرا مۇھىتىدىكى ئەمەلگە ئاشۇرۇلۇشى.
