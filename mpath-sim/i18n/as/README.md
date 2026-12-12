# নিৰ্ধাৰিত নেটৱৰ্ক আৰু NAT এমুলেটৰ

`mpath-sim`-এ বহু-পথ প্ৰ'ট'কলক সম্পূৰ্ণ মেমৰিত চলাব পাৰে: ভাৰ্চুৱেল ঘড়ীয়ে বিচ্ছিন্ন ঘটনা আগুৱাই নেয়, ৯-অৱস্থাৰ NAT গেটৱেই মেপিং আৰু ফিল্টাৰিং নিৰ্ধাৰণ কৰে, আৰু লিংকে কনফিগাৰেচন অনুসৰি বিলম্ব, পেকেট হ্ৰাস আৰু গতি-সীমা আৰোপ কৰে। একে ক'ডেই মিলিছেকেণ্ডৰ ভিতৰত মিনিট-স্তৰৰ WAN দৃশ্যপট চলাই পুনৰুৎপাদনযোগ্য ফলাফল দিব পাৰে।

ই বাস্তৱ নেটৱৰ্ক কাৰ্ডৰ সৈতে বান্ধ খোৱা নাই আৰু অসমকালীন ৰানটাইমৰ ওপৰতো নিৰ্ভৰ নকৰে। `SimWorld`-ৰ জৰিয়তে ন'ড, ছকেট, লিংক আৰু পাঞ্চিং হোষ্ট উপলব্ধ কৰাই দিয়ে, যাতে ইউনিট টেষ্ট আৰু ৰিগ্ৰেছন কেছে পোনপটীয়াকৈ ইয়াক চালনা কৰিব পাৰে।

## ব্যৱহাৰ আৰু ইণ্টাৰফেচ

```rust
//! নিৰ্ধাৰিত ভাৰ্চুৱেল নেটৱৰ্কত হেণ্ডশেক সম্পূৰ্ণ কৰি এটা ফ্ল' প্ৰেৰণ কৰাৰ উদাহৰণ।

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // স্থিৰ ছিডে পেকেট হ্ৰাস, জিটাৰ আৰু সময়-ক্ৰম সম্পূৰ্ণ পুনৰুৎপাদনযোগ্য কৰে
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

  // ভাৰ্চুৱেল ছকেট বাইণ্ড কৰি ছাৰ্ভাৰৰ পাব্লিক ঠিকনা লাভ কৰা
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // প্ৰতিবাৰে 2 ms ভাৰ্চুৱেল সময় আগুৱাই নিয়া, দুয়োপক্ষৰ হেণ্ডশেক সম্পূৰ্ণ নোহোৱালৈকে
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

  // এটা ফ্ল' প্ৰেৰণ কৰি প্ৰতিপক্ষত পঢ়া, শেষত FIN-ৰে সমাপ্ত কৰা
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
  println!("ভাৰ্চুৱেল সময় {:?}ত {} বাইট পোৱা গ'ল", world.elapsed(), got.len());
  Ok(())
}
```

সম্পূৰ্ণ ক'ড [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs)-ত আছে।

### `SimWorld`

`SimWorld::new(seed)`-এ ক্ল'ন কৰিব পৰা ৱৰ্ল্ড হেণ্ডল সৃষ্টি কৰে; একে ছিড আৰু কাৰ্যকলাপৰ ক্ৰমে একে ফলাফল দিয়ে।

- `add_node` / `add_node_with_nat`: ন'ড আৰু NAT আচৰণ যোগ কৰি ন'ড ID ঘূৰাই দিয়ে।
- `bind_socket` / `bind_socket_with_mtu`: ন'ডত ভাৰ্চুৱেল UDP বা TCP ছকেট বাইণ্ড কৰে।
- `node_pub_addr`: NAT মেপিংৰ পিছত ন'ডৰ পাব্লিক ঠিকনা লাভ কৰে।
- `set_node_profile` / `set_socket_profile`: লিংক পেৰামিটাৰ প্ৰতিস্থাপন কৰে।
- `set_blackout` / `set_socket_blackout`: লিংক বিচ্ছেদ অনুকৰণ কৰে।
- `rebind_nat`: ন'ডৰ পাব্লিক IP সলনি কৰি ৰ'মিং দৃশ্যপট অনুকৰণ কৰে।
- `node_stat`: সঞ্চিত প্ৰেৰণ-গ্ৰহণ, পেকেট হ্ৰাস আৰু ECN গণনা পঢ়ে।
- `now` / `elapsed` / `advance_by` / `step`: ভাৰ্চুৱেল সময় আগুৱাই নেয়।
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: পেকেট কেপচাৰ আৰু প্ৰতিটো পেকেটৰ হেডাৰ ট্ৰেচ।

### `LinkProfile`

একমুখী লিংকৰ ভৌতিক আৰু অপাৰেটৰ-সম্পৰ্কীয় বৈশিষ্ট্য বৰ্ণনা কৰে; ডিফ'ল্ট মান হৈছে 20 ms-ৰ এটা নিৰ্মল লিংক:

- `prop_delay`, `jitter`: প্ৰচাৰ বিলম্ব আৰু সমানভাৱে বিতৰিত জিটাৰ।
- `bw_bps`, `queue_byte_cap`: DropTail-ৰ বটলনেক বেণ্ডউইডথ আৰু কিউৰ সৰ্বোচ্চ সীমা।
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: এক-বেগ বা দ্বি-বেগ টোকেন বাকেট; পেকেট হ্ৰাস বা ECN মাৰ্কিং কৰিব পাৰে।
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: স্বতন্ত্ৰ পেকেট হ্ৰাস আৰু Gilbert-Elliott বাষ্ট হ্ৰাস।
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: অক্ৰমিকতা আৰু হেভি-টেইল বিলম্বৰ শীৰ্ষ।
- `ack_compress_span`: সৰু ACKসমূহ একত্ৰিত কৰে।
- `blackout`, `block_udp`, `mtu`: লিংক বিচ্ছেদ, কেৱল UDP অৱৰোধ আৰু পাথ MTU ব্লেকহ'ল।
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel সক্ৰিয় কিউ ব্যৱস্থাপনা।
- `tcp_rto`: নিৰ্ভৰযোগ্য TCP বাহকত পেকেট হ্ৰাসৰ পিছত পুনৰ-প্ৰেৰণৰ অপেক্ষা সময়।

`SimLinkStat`-এ প্ৰতি দিশৰ প্ৰেৰণ-গ্ৰহণ বাইট/পেকেটৰ সংখ্যা, লগতে যাদৃচ্ছিক, কিউ, টোকেন বাকেট, NAT, MTU, CoDel আৰু ব্লেকহ'লজনিত পেকেট হ্ৰাসৰ কাৰণ, ECN মাৰ্ক আৰু TCP পুনৰ-প্ৰেৰণৰ গণনা সংক্ষেপে ৰাখে।

### `SimNat`

`SimNat` হৈছে `NatType` অনুসৰি ৰুট কৰা বাস্তৱ অৱস্থাৰ গেটৱে: ক'নিক NAT-ৰ বাবে এণ্ডপইণ্ট-নিৰপেক্ষ মেপিং ৰাখে, ছিমেট্ৰিক NAT-ৰ বাবে লক্ষ্য টুপল অনুসৰি প'ৰ্ট বণ্টন কৰে, আৰু ক্ৰমে এণ্ডপইণ্ট-নিৰপেক্ষ, ঠিকনা-নিৰ্ভৰশীল আৰু প'ৰ্ট-নিৰ্ভৰশীল ইনবাউণ্ড ফিল্টাৰিং কাৰ্যান্বয়ন কৰে। `with_port_range`-এ মেপিং প'ৰ্ট স্পেচ সংকুচিত বা বিস্তাৰিত কৰিব পাৰে, যাৰে কঠিন ছিমেট্ৰিক দৃশ্যপট সৃষ্টি কৰিব পাৰি।

### ছেশ্যন চালনা

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: এযোৰ ছেশ্যনৰ প্ৰেৰণ-গ্ৰহণ আৰু টাইমাৰ আগুৱাই নেয়।
- `drive_flow_li(world, flow_li, step)`: একে বটলনেক ন'ড ভাগ কৰা একাধিক `SimFlow` একেলগে আগুৱাই নেয়।
- `run_pair(world, future_a, future_b, max_sim_dur)`: ভাৰ্চুৱেল সময়ত দুটা future একে সময়তে প'লিং কৰে; পাঞ্চিং আদি অসমকালীন প্ৰক্ৰিয়াৰ বাবে উপযুক্ত।

### পাঞ্চিং আৰু ৰিলে

`world.host(node_id)`-এ `SimPunchHost` ঘূৰাই দিয়ে, যিয়ে `mpath_punch::PunchHost` কাৰ্যান্বয়ন কৰি বাস্তৱ পাঞ্চিং কৌশলক অনুকূলিত ন'ডত চলাব পাৰে। `SimControlPair::new(world, ep_a, ep_b, one_way)`-এ প্ৰচাৰ বিলম্বযুক্ত এযোৰ নিয়ন্ত্ৰণ চেনেল সৃষ্টি কৰে আৰু একে সময়তে `ControlChannel` আৰু `PunchSignal` কাৰ্যান্বয়ন কৰে।

`RelayLink::new(inner, relay_addr, peer_addr, channel)`-এ যিকোনো লিংকত 4 বাইটৰ `ChannelData` হেডাৰ যোগ কৰি চেনেল অনুসৰি ৰিলে ট্ৰেফিক মাল্টিপ্লেক্স কৰে; `RelayQueue::push_drop_oldest` আৰু `PushOutcome`-এ সীমাবদ্ধ কিউ আৰু ড্ৰপ কৌশল প্ৰদান কৰে, আৰু `ChannelDataHdr`-এ হেডাৰ এনক'ডিং-ডিক'ডিং সম্পন্ন কৰে।

### পেকেট কেপচাৰ আৰু ট্ৰেচ

`PcapWriter`-এ libpcap ফৰ্মেটত লিখিব পাৰে, যাৰে Wireshark-ৰ সহায়ত পৰীক্ষা কৰা সহজ হয়; `SimPacketTrace`-এ প্ৰেৰণ কৰা প্ৰতিটো মেছেজৰ ন'ড, পেকেট প্ৰকাৰ, ক্ৰমসংখ্যা আৰু দৈৰ্ঘ্য ৰেকৰ্ড কৰে, যাৰে অভিধাৰ খৰচ আৰু FEC অনুপাত যাচাই কৰিব পাৰি।

### সম্পৰ্কীয় crateসমূহ

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：পৰীক্ষাধীন sans-I/O সেশন।
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：লিংক আৰু বাফাৰ অৱস্ট্ৰেকশ্বন।
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT প্ৰকাৰৰ সংজ্ঞা।
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：অনুকৰণ হোষ্টত পাঞ্চিং কৌশল চলোৱা।
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：একে সেশনৰ বাস্তৱ ৰাণটাইমত কাৰ্য্যৰূপীকৰণ।
