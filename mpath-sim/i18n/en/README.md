# Deterministic Network and NAT Simulator

`mpath-sim` runs multipath protocols entirely in memory: a virtual clock advances discrete events, a 9-state NAT gateway governs mapping and filtering, and links apply configured latency, loss, and rate limiting. The same code executes minute-scale WAN scenarios in milliseconds with fully reproducible results.

It binds to no real NIC and depends on no async runtime; instead it exposes nodes, sockets, links, and hole-punching hosts through `SimWorld` for unit tests and regression cases to drive directly.

## Usage and API

```rust
//! Demonstrates completing a handshake and transferring a stream over a deterministic virtual network.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // A fixed seed makes loss, jitter, and timing fully reproducible.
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

  // Bind a virtual socket and obtain the server's public address.
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Advance virtual time by 2 ms per step until both sides complete the handshake.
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

  // Send a stream, read it on the peer side, and close with a FIN.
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
  println!("virtual time {:?}, received {} bytes", world.elapsed(), got.len());
  Ok(())
}
```

See [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs) for the full code.

### `SimWorld`

`SimWorld::new(seed)` creates a clonable world handle; the same seed and operation sequence yield identical results.

- `add_node` / `add_node_with_nat`: add a node with NAT behavior; returns the node ID.
- `bind_socket` / `bind_socket_with_mtu`: bind a virtual UDP or TCP socket on a node.
- `node_pub_addr`: retrieve the node's public address after NAT mapping.
- `set_node_profile` / `set_socket_profile`: replace link parameters.
- `set_blackout` / `set_socket_blackout`: simulate a link outage.
- `rebind_nat`: reassign a node's public IP to cover roaming scenarios.
- `node_stat`: read cumulative TX/RX, loss, and ECN counters.
- `now` / `elapsed` / `advance_by` / `step`: advance virtual time.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: capture packets and per-packet header traces.

### `LinkProfile`

Describes the physical and carrier characteristics of a unidirectional link; the defaults represent a clean 20 ms link:

- `prop_delay`, `jitter`: propagation delay and uniform jitter.
- `bw_bps`, `queue_byte_cap`: DropTail bottleneck bandwidth and queue capacity.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: single- or dual-rate token bucket that may drop or mark ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: independent loss and Gilbert-Elliott burst loss.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: reordering and heavy-tail latency spikes.
- `ack_compress_span`: coalesce small ACKs.
- `blackout`, `block_udp`, `mtu`: link outage, UDP-only block, and path MTU black hole.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel active queue management.
- `tcp_rto`: retransmission timeout for a reliable TCP carrier after segment loss.

`SimLinkStat` aggregates per-direction TX/RX bytes and packets, loss causes (random, queue, token bucket, NAT, MTU, CoDel, black hole), ECN markings, and TCP retransmission counts.

### `SimNat`

`SimNat` is a stateful gateway dispatched by `NatType`: it maintains endpoint-independent mappings for cone NAT, assigns ports per destination tuple for symmetric NAT, and implements endpoint-independent, address-restricted, and port-restricted inbound filtering respectively. `with_port_range` narrows or widens the mapped port space to produce hard-symmetric scenarios.

### Driving Sessions

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`：Advances the I/O and timers for a session pair.
- `drive_flow_li(world, flow_li, step)`: advance multiple `SimFlow` groups concurrently, sharing a single bottleneck node.
- `run_pair(world, future_a, future_b, max_sim_dur)`: concurrently poll two futures on virtual time, suitable for async flows such as hole-punching.

### Hole Punching and Relaying

`world.host(node_id)` returns a `SimPunchHost` implementing `mpath_punch::PunchHost`, so real hole-punching strategies can run on simulated nodes. `SimControlPair::new(world, ep_a, ep_b, one_way)` creates a pair of control channels with propagation delay, implementing both `ControlChannel` and `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` prepends a 4-byte `ChannelData` header to any link, multiplexing relay traffic per channel; `RelayQueue::push_drop_oldest` and `PushOutcome` provide a bounded queue with a drop policy, and `ChannelDataHdr` handles header codec.

### Packet Capture and Traces

`PcapWriter` emits libpcap format for inspection in Wireshark; `SimPacketTrace` records the node, packet type, sequence number, and length of every sent packet, useful for asserting overhead and FEC ratios.

### Related Crates

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): the sans-I/O session under test.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): link and buffer abstractions.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT type definitions.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): hole-punching strategies running on simulated hosts.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): the same session implemented on a real runtime.
