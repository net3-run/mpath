# නිශ්චිත නෙට්වර්ක් සහ NAT අනුකරකය

`mpath-sim` මඟින් බහු-පථ ප්‍රොටෝකෝල පූර්ණ memory තුළ ක්‍රියාත්මක කළ හැකිය: virtual clock විසින් discrete events ඉදිරියට ගෙන යන අතර, 9-තත්ත්වය NAT gateway මapping සහ filtering තීරණය කරයි. Links සැකසුම් අනුව delay, packet loss, rate limiting යොදයි. එකම code base එකෙන් millisecond කිහිපයකින් minute-ගණන WAN scenarios සම්පූර්ණ කළ හැකි අතර, ප්‍රතිඵල නැවත නිෂ්පාදනය කළ හැකිය.

එය සැබෑ NIC කිසිවකට බැඳෙන්නේ නැත, async runtime එකකටත් රඳා නොපවතී. `SimWorld` හරහා nodes, sockets, links සහ hole-punch host අනාවරණය කර, unit tests සහ regression cases සෘජුවම drive කිරීමට ඉඩ සලසයි.

## භාවිතය සහ API

```rust
//! නිශ්චිත virtual network එකක handshake සම්පූර්ණ කර flow එකක් යවීම පෙන්වයි.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // fixed seed එකක් නිසා packet loss, jitter සහ timing සම්පූර්ණයෙන් reproducible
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

  // virtual socket එකක් බන්ඩ් කර, server එකේ public IP ලබාගන්න
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // දෙපාර්ශ්වයේ handshake සම්පූර්ණ වන තෙක් සෑම වතාවකම virtual time 2 ms කින් ඉදිරියට ගෙන යන්න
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

  // flow එකක් යවා, අනෙක් endpoint එකෙන් කියවා, අවසානයේ FIN සහිතව අවසන් කරන්න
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
  println!("virtual time {:?} වන විට {} bytes ලැබුණි", world.elapsed(), got.len());
  Ok(())
}
```

සම්පූර්ණ code [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs) හි දැක්වේ.

### `SimWorld`

`SimWorld::new(seed)` මඟින් cloneable world handle එකක් නිර්මාණය වේ; එකම seed සහ operation sequence එකට එකම ප්‍රතිඵලය ලබා දෙයි.

- `add_node` / `add_node_with_nat`: node සහ NAT conduct එක් කර, node ID ආපසු ලබා දෙයි.
- `bind_socket` / `bind_socket_with_mtu`: node එකක virtual UDP හෝ TCP socket එකක් බන්ඩ් කරයි.
- `node_pub_addr`: NAT mapping පසු node එකේ public address ලබා ගනී.
- `set_node_profile` / `set_socket_profile`: link parameters වෙනස් කරයි.
- `set_blackout` / `set_socket_blackout`: link disruption simulate කරයි.
- `rebind_nat`: node එකේ public IP වෙනස් කර, roaming scenarios පවතින ආකාරය simulate කරයි.
- `node_stat`: cumulative tx/rx, packet loss සහ ECN counters කියවයි.
- `now` / `elapsed` / `advance_by` / `step`: virtual time ඉදිරියට ගෙන යයි.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: packet capture සහ per-packet header trace.

### `LinkProfile`

එක්-දිශා link එකක physical සහ carrier characteristics විස්තර කරයි; default අගය 20 ms clean link එකකි:

- `prop_delay`, `jitter`: propagation delay සහ uniform jitter.
- `bw_bps`, `queue_byte_cap`: DropTail bottleneck bandwidth සහ queue cap.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: single-rate හෝ dual-rate token bucket; drop කිරීම හෝ ECN mark කිරීම සිදු කළ හැකිය.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: independent loss සහ Gilbert-Elliott burst loss.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: reordering සහ heavy-tail delay spikes.
- `ack_compress_span`: කුඩා ACK compress කරයි.
- `blackout`, `block_udp`, `mtu`: link down, UDP පමණක් block, path MTU blackhole.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel සක්‍රිය පෝලිම් කළමනාකරණය.
- `tcp_rto`: reliable TCP carrier එකක segment loss පසු retransmission wait.

`SimLinkStat` එක් එක් direction එකේ tx/rx bytes/packets සහ random, queue, token bucket, NAT, MTU, CoDel, blackhole වැනි loss causes, ECN marks සහ TCP retransmission counts සාරාංශ කරයි.

### `SimNat`

`SimNat` යනු `NatType` අනුව route කරන stateful gateway එකකි: cone NAT සඳහා endpoint-independent mappings පවත්වා ගනී, symmetric NAT සඳහා destination tuple අනුව ports වෙන් කරයි, endpoint-independent, address-dependent, port-dependent inbound filtering වරිං ක්‍රියාත්මක කරයි. `with_port_range` මඟින් mapping port space සීමා හෝ විහිදු වැඩි කළ හැකි අතර, strict symmetric scenarios නිර්මාණය කිරීමට භාවිත වේ.

### සැසි ධාවනය

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: සැසි යුගලයක tx/rx සහ timers ඉදිරියට ගෙන යයි.
- `drive_flow_li(world, flow_li, step)`: එකම bottleneck node බෙදාගන්නා `SimFlow` කණ්ඩායම් කිහිපයක් එකවර ඉදිරියට ගෙන යයි.
- `run_pair(world, future_a, future_b, max_sim_dur)`: virtual time මත futures දෙකක් concurrent වශයෙන් poll කරයි; hole-punching වැනි async ක්‍රියාවලි සඳහා සුදුසුය.

### Hole-punching සහ relay

`world.host(node_id)` මඟින් `SimPunchHost` ආපසු ලබා දෙයි; එය `mpath_punch::PunchHost` implement කර, සැබෑ hole-punching strategies simulated nodes මත ක්‍රියාත්මක කිරීමට ඉඩ සලසයි. `SimControlPair::new(world, ep_a, ep_b, one_way)` මඟින් propagation delay සහිත control channel යුගලයක් නිර්මාණය කර, `ControlChannel` සහ `PunchSignal` දෙකම implement කරයි.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` මඟින් ඕනෑම link එකකට 4-byte `ChannelData` header එකක් එක් කර, channel අනුව relay traffic multiplex කරයි; `RelayQueue::push_drop_oldest` සහ `PushOutcome` bounded queue සහ drop policy සපයයි; `ChannelDataHdr` header encode/decode සඳහා වේ.

### Packet capture සහ trace

`PcapWriter` මඟින් libpcap format එකට ලියිය හැකි අතර, Wireshark භාවිතයෙන් inspect කිරීමට පහසුය; `SimPacketTrace` send කරන ලද සෑම packet එකකම node, packet type, sequence number සහ length සටහන් කරයි; overhead සහ FEC ratio assertions සඳහා භාවිත වේ.

### සම්බන්ධ crates

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：පරීක්ෂණයට ලක්වන sans-I/O සැසිය.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)： සබැඳි සහ බෆර් අමූර්තීකරණ.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)： NAT වර්ග අර්ථ දැක්වීම්.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)： අනුකරණ පෝෂකය මත පන්චින් උපායමාර්ග ක්‍රියාත්මක කිරීම.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)： එකම සැසියේ සැබෑ ධාවන කාලයේ ක්‍රියාන්විතය.
