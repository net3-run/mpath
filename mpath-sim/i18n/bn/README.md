# নির্ধারক নেটওয়ার্ক ও NAT ইমুলেটর

`mpath-sim` মাল্টিপাথ প্রোটোকলকে সম্পূর্ণ মেমোরিতে চালায়: ভার্চুয়াল ঘড়ি ডিসক্রিট ইভেন্টগুলো এগিয়ে নেয়, ৯-স্টেটের NAT গেটওয়ে ম্যাপিং ও ফিল্টারিং নির্ধারণ করে, লিংকগুলো কনফিগারেশন অনুযায়ী বিলম্ব, প্যাকেট হারানো ও গতি-সীমা প্রয়োগ করে। একই কোড মিলিসেকেন্ডের মধ্যে মিনিট-স্তরের WAN পরিস্থিতি চালিয়ে পুনরুৎপাদনযোগ্য ফলাফল দিতে পারে।

এটি বাস্তব নেটওয়ার্ক ইন্টারফেসের সঙ্গে বাঁধা বা অ্যাসিঙ্ক্রোনাস রানটাইমের ওপর নির্ভর করে না; `SimWorld`-এর মাধ্যমে নোড, সকেট, লিংক ও পাঞ্চিং হোস্ট প্রকাশ করে, যাতে ইউনিট টেস্ট ও রিগ্রেশন কেসগুলো সরাসরি এগুলো চালাতে পারে।

## ব্যবহার ও ইন্টারফেস

```rust
//! নির্ধারক ভার্চুয়াল নেটওয়ার্কে হ্যান্ডশেক সম্পন্ন করে একটি ফ্লো প্রেরণের উদাহরণ।

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // স্থির সিড প্যাকেট হারানো, জিটার ও সময়ক্রমকে সম্পূর্ণ পুনরুৎপাদনযোগ্য করে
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

  // ভার্চুয়াল সকেট বাইন্ড করে সার্ভারের পাবলিক ঠিকানা পাওয়া
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // প্রতিবার ২ ms ভার্চুয়াল সময় এগিয়ে নেওয়া, যতক্ষণ না দুপক্ষের হ্যান্ডশেক সম্পন্ন হয়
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

  // একটি ফ্লো পাঠিয়ে বিপরীত প্রান্তে পড়া, শেষে FIN দিয়ে সমাপ্তি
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
  println!("ভার্চুয়াল সময় {:?}-এ {} বাইট পাওয়া গেছে", world.elapsed(), got.len());
  Ok(())
}
```

সম্পূর্ণ কোড দেখুন [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs)।

### `SimWorld`

`SimWorld::new(seed)` একটি ক্লোনযোগ্য ওয়ার্ল্ড হ্যান্ডল তৈরি করে; একই সিড ও অপারেশনের ক্রম একই ফলাফল দেয়।

- `add_node` / `add_node_with_nat`: নোড ও NAT আচরণ যোগ করে নোড ID ফেরত দেয়।
- `bind_socket` / `bind_socket_with_mtu`: নোডে ভার্চুয়াল UDP বা TCP সকেট বাইন্ড করে।
- `node_pub_addr`: NAT ম্যাপিংয়ের পর নোডের পাবলিক ঠিকানা পায়।
- `set_node_profile` / `set_socket_profile`: লিংকের প্যারামিটার প্রতিস্থাপন করে।
- `set_blackout` / `set_socket_blackout`: লিংক বিচ্ছেদ অনুকরণ করে।
- `rebind_nat`: নোডের পাবলিক IP বদলে রোমিং পরিস্থিতি অনুকরণ করে।
- `node_stat`: সঞ্চিত পাঠানো-পাওয়া, প্যাকেট হারানো ও ECN গণনা পড়ে।
- `now` / `elapsed` / `advance_by` / `step`: ভার্চুয়াল সময় এগিয়ে নেয়।
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: প্যাকেট ক্যাপচার ও প্রতিটি প্যাকেটের হেডার ট্রেস।

### `LinkProfile`

একটি একমুখী লিংকের ভৌত ও অপারেটর-সংক্রান্ত বৈশিষ্ট্য বর্ণনা করে; ডিফল্ট মান হলো ২০ ms-এর একটি পরিষ্কার লিংক:

- `prop_delay`, `jitter`: প্রসারণ বিলম্ব ও সমানভাবে বণ্টিত জিটার।
- `bw_bps`, `queue_byte_cap`: DropTail-এর বটলনেক ব্যান্ডউইডথ ও কিউর সর্বোচ্চ সীমা।
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: এক- বা দুই-হারের টোকেন বাকেট; প্যাকেট ফেলে দেওয়া বা ECN মার্ক করা যায়।
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: স্বাধীন প্যাকেট হারানো ও Gilbert-Elliott বার্স্ট প্যাকেট হারানো।
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: অক্রমবিন্যাস ও হেভি-টেইল বিলম্বের চূড়া।
- `ack_compress_span`：ছোট ACKগুলো একত্র করুন।
- `blackout`, `block_udp`, `mtu`: লিংক বিচ্ছেদ, শুধু UDP ব্লক, পাথ MTU ব্ল্যাকহোল।
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel অ্যাক্টিভ কিউ ম্যানেজমেন্ট।
- `tcp_rto`: নির্ভরযোগ্য TCP বাহকে প্যাকেট হারানোর পর পুনঃপ্রেরণের অপেক্ষা সময়।

`SimLinkStat` প্রতি দিকে পাঠানো-পাওয়া বাইট/প্যাকেটের সংখ্যা, সঙ্গে র‍্যান্ডম, কিউ, টোকেন বাকেট, NAT, MTU, CoDel ও ব্ল্যাকহোলসহ প্যাকেট হারানোর কারণ, ECN মার্ক ও TCP পুনঃপ্রেরণের গণনা সংক্ষেপে রাখে।

### `SimNat`

`SimNat` হলো `NatType` অনুযায়ী রুটিংকারী একটি বাস্তব-স্টেট গেটওয়ে: কনিক NAT-এর জন্য এন্ডপয়েন্ট-নিরপেক্ষ ম্যাপিং রাখে, সিমেট্রিক NAT-এর জন্য গন্তব্য-টুপল অনুযায়ী পোর্ট বরাদ্দ দেয় এবং যথাক্রমে এন্ডপয়েন্ট-নিরপেক্ষ, ঠিকানা-নির্ভর ও পোর্ট-নির্ভর ইনকামিং ফিল্টারিং বাস্তবায়ন করে। `with_port_range` ম্যাপিং পোর্টের পরিসর সংকুচিত বা প্রসারিত করতে পারে, যা হার্ড-সিমেট্রিক পরিস্থিতি তৈরিতে কাজে লাগে।

### সেশন চালানো

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: এক জোড়া সেশনের পাঠানো-পাওয়া ও টাইমার এগিয়ে নেয়।
- `drive_flow_li(world, flow_li, step)`: একই বটলনেক নোড ভাগ করে নেওয়া একাধিক `SimFlow` একসঙ্গে এগিয়ে নেয়।
- `run_pair(world, future_a, future_b, max_sim_dur)`: ভার্চুয়াল সময়ে দুটি future একযোগে পোল করে; পাঞ্চিংসহ অ্যাসিঙ্ক্রোনাস প্রক্রিয়ার জন্য উপযুক্ত।

### পাঞ্চিং ও রিলে

`world.host(node_id)` একটি `SimPunchHost` ফেরত দেয়, যা `mpath_punch::PunchHost` বাস্তবায়ন করে এবং বাস্তব পাঞ্চিং কৌশলকে সিমুলেটেড নোডে চালানোর সুযোগ দেয়। `SimControlPair::new(world, ep_a, ep_b, one_way)` প্রসারণ বিলম্বসহ এক জোড়া নিয়ন্ত্রণ চ্যানেল তৈরি করে এবং একই সঙ্গে `ControlChannel` ও `PunchSignal` বাস্তবায়ন করে।

`RelayLink::new(inner, relay_addr, peer_addr, channel)` যেকোনো লিংকে ৪ বাইটের `ChannelData` হেডার যোগ করে এবং চ্যানেল অনুযায়ী রিলে ট্রাফিক মাল্টিপ্লেক্স করে; `RelayQueue::push_drop_oldest` ও `PushOutcome` সীমাবদ্ধ কিউ ও ড্রপ কৌশল সরবরাহ করে, আর `ChannelDataHdr` হেডারের এনকোডিং ও ডিকোডিং দেখে।

### প্যাকেট ক্যাপচার ও ট্রেস

`PcapWriter` libpcap ফরম্যাটে লিখতে পারে, যাতে Wireshark দিয়ে পরীক্ষা করা সহজ হয়; `SimPacketTrace` প্রতিটি পাঠানো প্যাকেটের নোড, প্যাকেটের ধরন, সিকোয়েন্স নম্বর ও দৈর্ঘ্য রেকর্ড করে, যা ওভারহেড ও FEC-এর অনুপাত যাচাইয়ে কাজে লাগে।

### সংশ্লিষ্ট crate

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：পরীক্ষাধীন sans-I/O সেশন।
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：লিংক ও বাফার অ্যাবস্ট্র্যাকশন।
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT টাইপের সংজ্ঞা।
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：সিমুলেটেড হোস্টে পাঞ্চিং কৌশল পরিচালনা।
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：বাস্তব রানটাইমে একই সেশনের বাস্তবায়ন।
