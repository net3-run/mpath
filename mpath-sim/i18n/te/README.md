# నిర్ణయిత నెట్వర్క్ & NAT సిమ్యులేటర్

`mpath-sim` మల్టీ-పాత్ ప్రోటోకోల్‌లను శుద్ధ మెమరీలో నడుపుతుంది: వర్చువల్ క్లాక్ డిస్క్రీట్ ఈవెంట్లను ముందుకు నెడుతుంది, 9-స్థితి NAT గేట్‌వేయ్ మ్యాపింగ్ & ఫిల్టరింగ్ నిర్ణయిస్తుంది, లింకులు కాన్ఫిగరేషన్ ప్రకారం డిలే, ప్యాకెట్ లాస్, బ్యాండ్‌వీడ్త్ నియంత్రణను వర్తింపజేస్తాయి, ఒకే కోడ్ మిలిసెకన్లలో నిమిష-స్థాయి WAN దృశ్యాలను పూర్తి చేయగలదు & ఫలితాలు పునావృతం చేయవచ్చు.

ఇది నిజమైన NIC కు బైండ్ కాదు, అసింక్‌రనీస్ రంట్‌టైమ్ పై ఆధారపడదు; `SimWorld` ద్వారా నోడ్లు, socketలు, లింకులు, పంచ్-హోస్ట్‌లను బహిరంగం చేసి, యూనిట్ టెస్టులు & రీగ్రెషన్ కేసులకు నేరుగా డ్రైవ్ చేయడానికి అందుబాటులో ఉంచుతుంది.

## వినియోగం & ఇంటర్‌ఫేస్

```rust
//! నిర్ణయిత వర్చువల్ నెట్వర్క్‌లో హ్యాండ్‌షేక్ పూర్తి చేసి ఒక ఫ్లోను బదిలీ చేయడం చూపిస్తుంది.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // స్థిర సీడ్ ప్యాకెట్ లాస్, జిటర్ & టైమింగ్‌ను పూర్తిగా పునావృతం చేయబడేలా నిర్ధారిస్తుంది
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

  // వర్చువల్ socket బైండ్ చేసి, సర్వర్ వైపు పబ్లిక్ నెట్వర్క్ చిరునామాను పొందు
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // ప్రతిసారీ 2 ms వర్చువల్ సమయం ముందుకు నెడి, ఇరుపక్షాల హ్యాండ్‌షేక్ పూర్తి కావడం వరకు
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

  // ఒక ఫ్లోను పంపి, వ్యతిరేక పక్షం వద్ద అది చదివేసి, చివరికి FIN తో ముగించు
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
  println!("వర్చువల్ సమయం {:?} అందుకుంది {} బైటులు", world.elapsed(), got.len());
  Ok(())
}
```

పూర్తి కోడ్ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs) లో ఉంది.

### `SimWorld`

`SimWorld::new(seed)` క్లోన్ చేయగల వరల్డ్ హెండ్‌లు సృష్టిస్తుంది; ఒకే సీడ్ & ఆపరేషన్ క్రమం ఎల్లప్పుడూ ఒకే ఫలితాలను ఇస్తుంది.

- `add_node` / `add_node_with_nat`: నోడ్ & NAT ప్రవర్తనను జోడించి, నోడ్ ID తిరిగి ఇస్తుంది.
- `bind_socket` / `bind_socket_with_mtu`: నోడ్‌పై వర్చువల్ UDP లేదా TCP socket బైండ్ చేస్తుంది.
- `node_pub_addr`: NAT మ్యాపింగ్ తర్వాత ఆ నోడ్ యొక్క పబ్లిక్ నెట్వర్క్ చిరునామాను పొందుతుంది.
- `set_node_profile` / `set_socket_profile`: లింకు పరామితులను మార్చుతుంది.
- `set_blackout` / `set_socket_blackout`: లింకు విచ్ఛిన్నాన్ని సిమ్యులేట్ చేస్తుంది.
- `rebind_nat`: నోడ్ పబ్లిక్ IP మార్చుతూ రోమింగ్ సీన్‌లను కవర్ చేస్తుంది.
- `node_stat`: మొత్తం పంపిన/అందిన, ప్యాకెట్ లాస్ & ECN గణనలను చదువుతుంది.
- `now` / `elapsed` / `advance_by` / `step`: వర్చువల్ సమయాన్ని ముందుకు నెడుతుంది.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: ప్యాకెట్ క్యాప్చర్ & ప్యాకెట్-ప్రతి-ప్యాకెట్ హెడర్ ట్రేస్.

### `LinkProfile`

ఒక ఒక-దిశ లింకు యొక్క భౌతిక & ఓపరేటర్ లక్షణాలను వివరిస్తుంది; డిఫాల్ట్ విలువలు 20 ms నిరవదించిన లింకును సూచిస్తాయి:

- `prop_delay`, `jitter`: ప్రసరణ డిలే & సమాన జిటర్.
- `bw_bps`, `queue_byte_cap`: DropTail బానల్‌నెక్ బ్యాండ్‌వీడ్త్ & క్యూ పరిమితి.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: ఏక-రేట్ లేదా ద్వై-రేట్ టోకెన్ బకెట్; ప్యాకెట్ లాస్ లేదా ECN మార్కింగ్ చేయగలదు.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: స్వతంత్ర ప్యాకెట్ లాస్ & Gilbert-Elliott బర్స్ట్ లాస్.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: రీ-ఆర్డరింగ్ & హెవీ-టైల్ డిలే స్పీక్స్.
- `ack_compress_span`: చిన్న ACKలను ఒకటిగా కలిపి ఒకటే ACK అని మారుస్తుంది.
- `blackout`, `block_udp`, `mtu`: లింకు విచ్ఛేదనం, UDP మాత్రమే బ్లాక్, పాత్ MTU బ్లాక్‌హోల్.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel ఎక్టివ్ క్యూ మేనేజ్‌మెంట్.
- `tcp_rto`: వైదేమ్య-సాధన TCP క్యారియర్ సెగ్మెంట్ లాస్ తర్వాత రీ-ట్రాన్స్‌మిషన్ వేచిబడే సమయం.

`SimLinkStat` ప్రతి దిశలో పంపిన/అందిన బైటులు & ప్యాకెట్ల సంఖ్యను, అలాగే రేండ్మ్, క్యూ, టోకెన్ బకెట్, NAT, MTU, CoDel, బ్లాక్‌హోల్ వంటి ప్యాకెట్ లాస్ కారణాలను & ECN మార్కింగ్, TCP రీ-ట్రాన్స్‌మిషన్ గణనలను సంగ్రహించుతుంది.

### `SimNat`

`SimNat` అనేది `NatType` ప్రకారం రౌటింగ్ చేయబడే నిజమైన స్థితి గేట్‌వేయ్: కోనికల్ NAT కు ఎండ్‌పాయింట్-ఆగ్నాస్టిక్ మ్యాపింగ్‌ను నిర్వహిస్తుంది, సిమెట్రిక్ NAT కు డెస్టినేషన్ టుపుల్‌ల ద్వారా పోర్ట్‌లను కేటాయిస్తుంది; ఎండ్‌పాయింట్-ఆగ్నాస్టిక్, అడ్రస్-డిపెండెంట్, పోర్ట్-డిపెండెంట్ ఇన్‌బౌండ్ ఫిల్టరింగ్‌లను వరుసగా అమలు చేస్తుంది. `with_port_range` ద్వారా మ్యాపింగ్ పోర్ట్ స్పేస్‌ను తగ్గించవచ్చు లేదా విస్తరించవచ్చు; ఘాటైన సిమెట్రీ సీన్‌లను సృష్టించడానికి ఉపయోగపడుతుంది.

### సెషన్ డ్రైవింగ్

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: ఒక జంట సెషన్ల ట్రాన్స్‌మిషన్/రిసీప్షన్ & టైమర్‌లను ముందుకు నెడుతుంది.
- `drive_flow_li(world, flow_li, step)`: ఒకే బానల్‌నెక్ నోడ్‌ను భాగస్వామ్యంగా అనేక `SimFlow` సమూహాలను అదే సమయంలో ముందుకు నెడుతుంది.
- `run_pair(world, future_a, future_b, max_sim_dur)`: వర్చువల్ సమయంలో రెండు futureలను సమాంతర పోలింగ్ చేస్తుంది; పంచ్-హోల్ వంటి అసింక్‌రనీస్ ప్రక్రియలకు అనువైనది.

### పంచ్-హోల్ & రిలే

`world.host(node_id)` `SimPunchHost` తిరిగి ఇస్తుంది, `mpath_punch::PunchHost` అంతరం అమలు చేసి, నిజమైన పంచ్-హోల్ పాలసీలను సిమ్యులేటెడ్ నోడ్లపై నడుపుతుంది. `SimControlPair::new(world, ep_a, ep_b, one_way)` ప్రసరణ డిలేతో రెండు కంట్రోల్ ఛానెల్‌లను సృష్టిస్తుంది; `ControlChannel` & `PunchSignal` రెండూ అమలు చేస్తుంది.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` ఏదైనా లింక్‌పై 4-బైటు `ChannelData` హెడర్‌ను జోడించి, ఛానెల్ ప్రకారం రిలే ట్రాఫిక్‌ను రీయూస్ చేస్తుంది; `RelayQueue::push_drop_oldest` & `PushOutcome` బౌండెడ్ క్యూ & డ్రాప్ పాలసీని అందిస్తాయి; `ChannelDataHdr` హెడర్ కోడింగ్/డికోడింగ్‌ను నిర్వహిస్తుంది.

### ప్యాకెట్ క్యాప్చర్ & ట్రేస్

`PcapWriter` libpcap ఫార్మాట్‌లో రాయగలదు, Wireshark తో పరీక్షించడానికి సౌలభ్యం ఇస్తుంది; `SimPacketTrace` ప్రతి పంపిన ప్యాకెట్‌కు నోడ్, ప్యాకెట్ రకం, సీరియల్ నంబర్ & లెంగ్త్‌ను రికార్డ్ చేసి, ఓవర్‌హెడ్ & FEC నిష్పత్తిని వాల్దేయడానికి ఉపయోగపడుతుంది.

### సంబంధిత క్రేట్లు

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：పరీక్షించబడే sans-I/O సెషన్.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：లింక్ మరియు బఫర్ అబ్‌స్ట్రాక్షన్.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT రకం నిర్వచనాలు.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：అనుకరణ హోస్ట్‌పై పంచ్‌హోల్ వ్యూహాలను నడపడం.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：నిజమైన రన్‌టైమ్‌పై అదే సెషన్ అమలు.
