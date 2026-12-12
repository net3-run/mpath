# ស៊ីមុយឡាទែបណ្តាញកំណត់ទុតិក និង NAT

`mpath-sim` អនុវត្តពិធីសារៈមហាផ្លូវក្នុងអង្គចងចាំសុទ្ធ៖ នាឡិកាសន្សឹម្យរុញព្រឹត្តិការណ៍ឌីស្ក្រីត គ្រង NAT ៩ស្ថានភាពកំណត់ផែនទី និងរំលង លីង់តាមការកំណត់ដាក់ពេលវេលា បាត់ការបាច់ និងកម្រិតល្បឿន កូដដូចគ្នាអាចរត់បញ្ចប់ស្ថានភាព WAN កម្រិតនាទីក្នុងរយៈមីលីវិនាទី ហើយលទ្ធផលអាចឡើងវិញ។

វាមិនភ្ជាប់ម៉ាស៊ីនបណ្តាញពិត ក៏មិនពឹងផ្អែកលើរ៉ាន់ថាយមអស៊ីងក្រុងទេ តាមរយៈ `SimWorld` បើកចំណុច socket លីង់ និងម្ចាស់ភ្ជា ដើម្បីឱ្យករណីតេស្តឯកតា និងករណីត្រឡប់បញ្ជាផ្ទាល់។

## ការប្រើប្រាស់ និងប្រអប

```rust
//! បង្ហាញការចាប់ដៃ និងដំណើរផ្ទេរស្ត្រីមមួយក្នុងបណ្តាញសន្សឹម្យកំណត់ទុតិក។

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // ពូជថេរធ្វើឱ្យការបាត់បង់ការបាច់ ការរំញ័រ និងលំដាប់ពេលវេលាអាចឡើងវិញបានទាំងស្រុង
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

  // ភ្ជាប់ socket សន្សឹម្យ ហើយទទួលបានអាសយដ្ឋានសាធារណៈខាងសេវា
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // រុញពេលវេលាសន្សឹម្យ 2 ms ម្តង រហូតដល់ការចាប់ដៃគូបញ្ចប់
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

  // ផ្ញើស្ត្រីមមួយហើយអាននៅទីតាំងម្ខាងទៀត ចុងបញ្ចប់បញ្ចប់ដោយ FIN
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
  println!("ពេលវេលាសន្សឹម្យ {:?} ទទួលបាន {} បៃត", world.elapsed(), got.len());
  Ok(())
}
```

កូដពេញលេញមើល [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs)។

### `SimWorld`

`SimWorld::new(seed)` បង្កើត handle ពិភពដែលអាចចម្លងបាន ពូជ និងលំដាប់សកម្មភាពដូចគ្នាផ្តល់លទ្ធផលដូចគ្នា។

- `add_node` / `add_node_with_nat`：បញ្ចូលចំណុច និងឥរិយាបថ NAT ទ្រង់ត្រឡប់ ID ចំណុច។
- `bind_socket` / `bind_socket_with_mtu`：ភ្ជាប់ socket UDP ឬ TCP សន្សឹម្យនៅលើចំណុច។
- `node_pub_addr`：យកអាសយដ្ឋានសាធារណៈរបស់ចំណុចក្រោយការផែនទី NAT។
- `set_node_profile` / `set_socket_profile`：បម្លែងប៉ារ៉ាម៉ែត្រលីង់។
- `set_blackout` / `set_socket_blackout`：ស៊ីមុយឡាទីការដាច់ខាតលីង់។
- `rebind_nat`：ធ្វើឱ្យចំណុចផ្លាស់ប្តូរ IP សាធារណៈ ដណ្តើមស្ថានភាពធ្យន់។
- `node_stat`：អានបរិមាណផ្ញើ/ទទួលសន្សាប់ ការបាត់បង់ការបាច់ និងតម្លើង ECN។
- `now` / `elapsed` / `advance_by` / `step`：រុញពេលវេលាសន្សឹម្យ។
- `enable_pcap` / `take_pcap`、`enable_trace` / `take_trace`：ចាប់យកការបាច់ និងតាមតាមក្បាលបាច់ម្នងមួយ។

### `LinkProfile`

កំណត់លក្ខណៈរូបវិទ្យា និងលក្ខណៈរបស់ប្រតិបត្តិករ នៃ link ទិសដៅតែមួយ ដោយតម្លៃលំនាំដើមគឺ link ស្អាត 20 ms៖

- `prop_delay`、`jitter` ពេលវេលាសាយភាយ និងភ្ញោងសមាធិ។
- `bw_bps`、`queue_byte_cap` ទទឹង bottleneck នៃ DropTail និងកម្រិតខាងលើជួរ។
- `policer_bps`、`policer_burst_byte`、`policer_peak_bps`、`policer_peak_burst_byte`、`policer_ecn` ដើមកូនកាក់អនុភាព ១ ឬ ២ អត្រា អាចបាត់បង់កញ្ចប់ ឬដាក់ស្លាក ECN។
- `loss_ppm`、`ge_enter_ppm`、`ge_stay_ppm` ការបាត់បង់កញ្ចប់ឯករាជ្ជមាត្រ និង Gilbert-Elliott ការបាត់បង់កញ្ចប់ជាគ្រុះ។
- `reorder_ppm`、`reorder_delay`、`heavy_tail_ppm`、`heavy_tail_delay` ការប្តូរលំដាប់ និងពេលវេលាពន្យារខ្លាំង។
- `ack_compress_span` រុំ ACK តូចៗ។
- `blackout`、`block_udp`、`mtu` ការផ្តាច់ link ទប់ស្កាត់តែ UDP black hole នៃ path MTU។
- `codel_target`、`codel_interval`、`codel_ecn` ការគ្រប់គ្រងជួរដោយសកម្ម CoDel។
- `tcp_rto` ពេលរង់ចាំបញ្ជូនម្តងទៀត បន្ទាប់ពី TCP ដែលអាចទុកចិត្តបាន បាត់បង់ឈ្នូត។

`SimLinkStat` សរុបបាយត/កញ្ចប់ ដែលបានផ្ញើ/ទទួល រៀងៗទិស ព្រមទាំងមូលហេតុបាត់បង់កញ្ចប់ (ចោក្យា, ជួរ, ដើមកូនកាក់, NAT, MTU, CoDel, black hole) និងស្លាក ECN ការរាប់ TCP បញ្ជូនម្តងទៀត។

### `SimNat`

`SimNat` គឺជា gateway មានស្ថានភាពពិត ដំណើរការតាម `NatType` គាំទ្រ mapping មិនពឹងលើ endpoint សម្រាប់ cone NAT ចែកចាយ port តាម destination tuple សម្រាប់ symmetric NAT និងអនុវត្តការពិច្ចរណកម្ម inbound មិនពឹងលើ endpoint ពឹងលើ address និងពឹងលើ port រៀងៗខ្លួន។ `with_port_range` អាចបង្រួម ឬពង្រីកលំហ port ដែលបាន map ប្រើសម្រាប់បង្កើតស្ថានភាព symmetric ខ្លាំង។

### ដឹកនាំសំណាប

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)` លើកមុខងារផ្ញើ/ទទួល និង timer សម្រាប់គូ session មួយ។
- `drive_flow_li(world, flow_li, step)` លើកមុខងារ `SimFlow` ច្រើនក្រុម ក្នុងពេលតែមួយ ដោយចែករំលែក bottleneck node តែមួយ។
- `run_pair(world, future_a, future_b, max_sim_dur)` រៀបចំ future ពីរ ក្នុងពេលវេលាសិទ្ធិ ក្នុងពេលតែមួយ សមស្របសម្រាប់លំហាត់ async ដូចជា hole-punching។

### Hole-punching និង relay

`world.host(node_id)` ត្រឡប់ `SimPunchHost` អនុវត្ត `mpath_punch::PunchHost` អនុញ្ញាតឱ្យយុទ្ធសាស្ត្រ hole-punching ពិត ដំណើរការលើ simulation node។ `SimControlPair::new(world, ep_a, ep_b, one_way)` បង្កើតគូ control channel ដែលមានពេលវេលាសាយភាយ អនុវត្តទាំង `ControlChannel` និង `PunchSignal`។

`RelayLink::new(inner, relay_addr, peer_addr, channel)` បន្ថែម header `ChannelData` 4 បៃ លើ link ណាមួយ multiplex relay traffic តាម channel ចំណែង; `RelayQueue::push_drop_oldest` និង `PushOutcome` ផ្តល់ជួរមានកម្រិត និងយុទ្ធសាស្ត្របង្កាប់ `ChannelDataHdr` ខិតខំ header encode/decode។

### ចាប់កញ្ចប់ និង trace

`PcapWriter` អាចសរសេរជា format libpcap ងាយស្រួលពិនិត្យជាមួយ Wireshark ចំណែង; `SimPacketTrace` កត់ត្រាប់ node ប្រភេទកញ្ចប់ លេខប្រលោមលំដាប់ និងទំហំ នៃកញ្ចប់ម្តងៗ ដែលបានផ្ញើ សម្រាប់ពិនិត្យ overhead និងផលធៀប FEC។

### crate ពាក់ព័ន្ធ

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)៖ សេសិន sans-I/O ដែលត្រូវត្រួតពិនិត្យ។
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)៖ អាប់ស្ត្រាក់សាន់របស់បន្ទាត់និងប៊ុហ្វ។
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)៖ ការកំណត់ប្រភេទ NAT។
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)៖ ដំណើរការយុទ្ធសាស្ត្រវាយឆ្លងលើម៉ាស៊ីនមេសាកល្បង។
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)៖ ការអនុវត្តសេសិនដូចគ្នាលើបរិយាកាសដំណើរការពិត។
