# Deterministic Network at NAT Emulator

`mpath-sim` pinapatakbo ang mga multi-path protocol sa memorya lamang: isang virtual clock ang nagpapausad ng mga discrete event, isang 9-state NAT gateway ang nagtatakda ng mga mapping at filtering, ang mga link ay naglalagay ng delay, packet loss, at rate limiting ayon sa configuration. Ang parehong code ay kayang tapusin sa loob ng ilang millisecond ang isang WAN scenario na tumatagal ng ilang minuto, habang nananatiling reproducible ang mga resulta.

Hindi ito nakatali sa anumang tunay na network card, at hindi rin ito umaasa sa asynchronous runtime. Sa pamamagitan ng `SimWorld`, inilalantad nito ang mga node, socket, link, at hole-punching host para direktang kontrolin ng mga unit test at regression case.

## Paggamit at mga Interface

```rust
//! Ipinapakita nito ang pagkumpleto ng handshake at pagpapadala ng isang flow sa loob ng isang deterministic virtual network.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Ang fixed seed ay ginagawang ganap na reproducible ang packet loss, jitter, at timing.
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

  // I-bind ang virtual socket at kunin ang public address ng server.
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Paunlarin ang virtual time nang 2 ms sa bawat hakbang, hanggang makumpleto ng magkabilang panig ang handshake.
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

  // Magpadala ng isang flow at basahin ito sa kabilang dulo, pagkatapos ay tapusin gamit ang FIN.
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
  println!("Sa virtual time {:?}, nakatanggap ng {} bytes", world.elapsed(), got.len());
  Ok(())
}
```

Ang kumpletong code ay nasa [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

Ang `SimWorld::new(seed)` ay lumilikha ng isang ma-clone na world handle; ang parehong seed at sequence ng mga operasyon ay magbubunga ng parehong resulta.

- `add_node` / `add_node_with_nat`: Nagdaragdag ng node at NAT behavior, at nagbabalik ng node ID.
- `bind_socket` / `bind_socket_with_mtu`: Nagba-bind ng virtual UDP o TCP socket sa isang node.
- `node_pub_addr`: Kinukuha ang public address ng node pagkatapos ng NAT mapping.
- `set_node_profile` / `set_socket_profile`: Pinapalitan ang mga parameter ng link.
- `set_blackout` / `set_socket_blackout`: I-simulate ang pagkaputol ng link.
- `rebind_nat`: Pilitin ang node na magpalit ng pampublikong IP, para i-coverage ang mga sitwasyon ng roaming.
- `node_stat`: Basahin ang kabuuang bilang ng natanggap at naipadala, packet loss, at ECN count.
- `now` / `elapsed` / `advance_by` / `step`: I-advance ang virtual time.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: Paghuhuli ng packet at track ng header ng bawat packet.

### `LinkProfile`

Inilalarawan ang mga pisikal at operator na katangian ng isang one-way link; ang default ay isang malinis na 20 ms link:

- `prop_delay`, `jitter`: Propagation delay at uniform jitter.
- `bw_bps`, `queue_byte_cap`: DropTail bottleneck bandwidth at queue limit.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: Single-rate o dual-rate token bucket; maaaring mag-drop ng packet o mag-mark ng ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: Independent packet loss at Gilbert-Elliott burst loss.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: Reordering at heavy-tail delay spikes.
- `ack_compress_span`: Pagsamahin ang mga maliit na ACK.
- `blackout`, `block_udp`, `mtu`: Link blackout, pag-block sa UDP lamang, at path MTU black hole.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel active queue management.
- `tcp_rto`: Re-transmission wait pagkatapos mawala ang segment sa reliable na TCP transport.

Ang `SimLinkStat` ay nagbubuod ng byte at packet count sa bawat direksyon, pati na ang mga sanhi ng packet loss tulad ng random, queue, token bucket, NAT, MTU, CoDel, at black hole, kasama ang ECN marking at TCP retransmission count.

### `SimNat`

Ang `SimNat` ay isang stateful gateway na naggagawa ng routing ayon sa `NatType`: para sa cone NAT, pinapanatili nito ang endpoint-independent mapping; para sa symmetric NAT, naglalaan ng port ayon sa destination tuple, at ipinapatupad ang endpoint-independent, address-dependent, at port-dependent na inbound filtering. Ang `with_port_range` ay maaaring magpakitid o magpalawak ng port space para sa mapping, upang lumikha ng hard-symmetric na sitwasyon.

### Pag-drive ng session

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: I-advance ang pagpapadala, pagtanggap, at timers ng isang pares ng session.
- `drive_flow_li(world, flow_li, step)`: Sabay-sabay na i-advance ang maraming grupo ng `SimFlow` na nagbabahagi ng isang bottleneck node.
- `run_pair(world, future_a, future_b, max_sim_dur)`: Sabay-sabay na i-poll ang dalawang future sa virtual time; angkop para sa mga asynchronous na proseso tulad ng hole punching.

### Hole punching at relay

Ang `world.host(node_id)` ay nagbabalik ng `SimPunchHost`, na nagpapatupad ng `mpath_punch::PunchHost` upang mapatakbo ang tunay na hole punching strategy sa mga simulated node. Ang `SimControlPair::new(world, ep_a, ep_b, one_way)` ay lumilikha ng isang pares ng control channel na may propagation delay, at sabay na nagpapatupad ng `ControlChannel` at `PunchSignal`.

Ang `RelayLink::new(inner, relay_addr, peer_addr, channel)` ay nagdaragdag ng 4-byte na `ChannelData` header sa anumang link, at ginagamit ang channel upang i-multiplex ang relay traffic; ang `RelayQueue::push_drop_oldest` at `PushOutcome` ay nagbibigay ng bounded queue at discard policy, habang ang `ChannelDataHdr` ang responsable sa pag-encode at pag-decode

### Pag-capture ng packet at pagsubaybay

Maaaring magsulat ang `PcapWriter` sa format ng libpcap, upang madaling suriin gamit ang Wireshark; itinatala naman ng `SimPacketTrace` ang node, uri ng packet, sequence number, at haba ng bawat naipadalang packet, na ginagamit sa pag-assert ng overhead at proporsyon ng FEC.

### Mga kaugnay na crate

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：Ang sinusuring sans-I/O na session。
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Abstraksyon ng link at buffer。
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：Mga kahulugan ng uri ng NAT。
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Pagpapatupad ng diskarte sa hole punching sa isang simulated host。
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Implementasyon ng parehong session sa isang tunay na runtime。
