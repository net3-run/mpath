# ನಿರ್ವ್ಯತಿರಕ್ತ ಜಾಲಸಂಕುತಿ ಮತ್ತು NAT ಸಿಮುಲೇಟರ್

`mpath-sim` ಹಲವು-ಪಾತ ಪ್ರೋಟೋಕಲ್‌ಗಳನ್ನು ಶುದ್ಧ ಮೆಮೊರಿಯಲ್ಲಿ ಚಲಿಸುವಂತೆ ಮಾಡುತ್ತದೆ: ವರ್ಚುವಲ್ ಕ್ಲಾಕ್ ದ್ವಿದ್ವಾರ್ತೀಯ ಘಟನೆಗಳನ್ನು ಮುನ್ನಡೆಸುತ್ತದೆ, 9-ಸ್ಥಿತಿಯ NAT ಗೇಟ್‌ವೇ ಮ್ಯಾಪ್ಪಿಂಗ್ ಮತ್ತು ಫಿಲ್ಟರಿಂಗ್ ನಿರ್ಧರಿಸುತ್ತದೆ, ಲಿಂಕ್‌ಗಳು ವಿನ್ಯಾಸದ ಪ್ರಕಾರ ವಳತೆ, ಪ್ಯಾಕೆಟ್ ಒಲೆಶಿ, ಬೆಲ್‌ರೇಟ್ ಮಿತಿ ಅನ್ವಯಿಸುತ್ತವೆ, ಒಂದೇ ಕೋಡ್ ಮಿಲಿಸೆಕೆಂಡ್‌ಗಳಲ್ಲಿ ನಿಮಿಷ-ತೋರಾತಿ WAN ದೃಶ್ಯಗಳನ್ನು ಮುಗಿಸಬಹುದು ಮತ್ತು ಫಲಿತಾಂಶ ಪುನರ್ನಿರ್ಮಿಸಬಹುದು.

ಇದು ನಿಜವಾದ ನೆಟ್‌ವರ್ಕ್ ಕಾರ್ಡ್‌ಗೆ ಬಂಧಿಸಲ್ಪಡುವುದಿಲ್ಲ ಅಥವಾ ಅಸಿಂಕ್ ರನ್‌ಟೈಮ್‌ಗೆ ಅವಲಂಬಿಸುವುದಿಲ್ಲ, `SimWorld` ಮೂಲಕ ನೋಡ್‌ಗಳು, ಸಾಕೆಟ್‌ಗಳು, ಲಿಂಕ್‌ಗಳು ಮತ್ತು ಪಂಚ್ ಹೋಸ್ಟ್‌ಗಳನ್ನು ಬಹಿರಂಗಪಡಿಸುತ್ತದೆ, ಯೂನಿಟ್ ಟೆಸ್ಟ್‌ಗಳು ಮತ್ತು ರೆಗ್ರೆಷನ್ ಕೇಸ್‌ಗಳಿಗೆ ನೇರ ಚಾಲನೆಗೆ ಒದಗಿಸುತ್ತದೆ.

## ಬಳಕೆ ಮತ್ತು ಇಂಟರ್ಫೇಸ್

```rust
//! ನಿರ್ವ್ಯತಿರಕ್ತ ವರ್ಚುವಲ್ ಜಾಲಸಂಕುತಿಯಲ್ಲಿ ಹ್ಯಾಂಡ್‌ಶೇಕ್ ಪೂರ್ಣಗೊಳಿಸಿ ಒಂದು ಸ್ಟ್ರೀಮ್ ಸಾಗಿಸುವುದನ್ನು ತೋರಿಸುತ್ತದೆ.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // ನಿರ್ದಿಷ್ಟ ಸೀಡ್ ಪ್ಯಾಕೆಟ್ ಒಲೆಶಿ, ಜಿಟರ್ ಮತ್ತು ಸಮಯ-ಪ್ರತಿಕ್ರಮೆಯನ್ನು ಸಂಪೂರ್ಣವಾಗಿ ಪುನರ್ನಿರ್ಮಿಸುವಂತೆ ಮಾಡುತ್ತದೆ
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

  // ವರ್ಚುವಲ್ ಸಾಕೆಟ್ ಬೈಂಡ್ ಮಾಡಿ, ಸರ್ವರ್‌ನ ಪಬ್ಲಿಕ್ ನೆಟ್‌ವರ್ಕ್ ಅದ್ರೆಸ್ ಪಡೆಯಿರಿ
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // ಪ್ರತಿ ಬಾರಿ 2 ms ವರ್ಚುವಲ್ ಸಮಯ ಮುನ್ನಡೆಸಿ, ಎರಡೂ ಕಡೆಗಳೂ ಹ್ಯಾಂಡ್‌ಶೇಕ್ ಪೂರ್ಣಗೊಳ್ಳುವವರೆಗೆ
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

  // ಒಂದು ಸ್ಟ್ರೀಮ್ ಕಳುಹಿಸಿ ವಿರುದ್ಧ ತುದಿಯಲ್ಲಿ ಓದಿ, ಕೊನೆಯಲ್ಲಿ FIN ಜೊತೆಗೆ ಮುಗಿಸಿ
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
  println!("ವರ್ಚುವಲ್ ಸಮಯ {:?} {} ಬೈಟ್ಸ್ ಪಡೆದುಕೊಂಡಿದೆ", world.elapsed(), got.len());
  Ok(())
}
```

ಸಂಪೂರ್ಣ ಕೋಡ್ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs) ನೋಡಿ.

### `SimWorld`

`SimWorld::new(seed)` ಕ್ಲೋನ್ ಮಾಡಬಹುದಾದ ವರ್ಲ್ಡ್ ಹ್ಯಾಂಡಲ್‌ನನ್ನು ರಚಿಸುತ್ತದೆ, ಒಂದೇ ಸೀಡ್ ಮತ್ತು ಕ್ರಿಯಾ ಸಮಯವು ಒಂದೇ ಫಲಿತಾಂಶವನ್ನು ನೀಡುತ್ತದೆ.

- `add_node` / `add_node_with_nat`: ನೋಡ್ ಮತ್ತು NAT ವರ್ತನೆಯನ್ನು ಸೇರಿಸಿ, ನೋಡ್ ID ಪರತಿಸುತ್ತದೆ.
- `bind_socket` / `bind_socket_with_mtu`: ನೋಡ್‌ನಲ್ಲಿ ವರ್ಚುವಲ್ UDP ಅಥವಾ TCP ಸಾಕೆಟ್ ಬೈಂಡ್ ಮಾಡಿ.
- `node_pub_addr`: NAT ಮ್ಯಾಪ್ಪಿಂಗ್‌ನ ನಂತರ ನೋಡ್‌ನ ಪಬ್ಲಿಕ್ ನೆಟ್‌ವರ್ಕ್ ಅದ್ರೆಸ್ ಪಡೆಯಿರಿ.
- `set_node_profile` / `set_socket_profile`: ಲಿಂಕ್ ಪ್ಯಾರಾಮೀಟರ್‌ಗಳನ್ನು ಬದಲಿಸಿ.
- `set_blackout` / `set_socket_blackout`: ಲಿಂಕ್ ಬಿಗಿಲು ಆನ್ಸಿಮೇಷನ್ ಮಾಡಿ.
- `rebind_nat`: ನೋಡ್‌ಗೆ ಪಬ್ಲಿಕ್ IP ಬದಲಿಸಲು, ರೋಮಿಂಗ್ ಸ್ಥಿತಿಯನ್ನು ಒಳಗೊಳ್ಳಿ.
- `node_stat`: ಒಟ್ಟು ಸಾಗಣೆ/ಪ್ರಾಪ್ತಿ, ಪ್ಯಾಕೆಟ್ ಒಲೆಶಿ ಮತ್ತು ECN ಲೆಕ್ಕಗಳನ್ನು ಓದಿ.
- `now` / `elapsed` / `advance_by` / `step`: ವರ್ಚುವಲ್ ಸಮಯ ಮುನ್ನಡೆಸಿ.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: ಪ್ಯಾಕೆಟ್ ಕ್ಯಾಪ್ಚರ್ ಮತ್ತು ಪ್ಯಾಕೆಟ್-ಒಂದರ-ದಾರಿ ಹೆಡರ್ ಟ್ರೇಸ್.

### `LinkProfile`

ಒಂದು ಏಕ-ದಿಕ್ಕಿನ ಲಿಂಕಿನ ಭೌತಿಕ ಮತ್ತು ಕಾರ್ಯನೀವಿ ಲಕ್ಷಣಗಳನ್ನು ವಿವರಿಸುತ್ತದೆ, ಮಿತಿ ಮೌಲ್ಯವೆಂದರೆ 20 ms ನಿರ್ಮಲ ಲಿಂಕ್:

- `prop_delay`, `jitter`: ಪ್ರಸರಣ ವಳತೆ ಮತ್ತು ಸಮಾನ ಜಿಟರ್.
- `bw_bps`, `queue_byte_cap`: ಡ್ರಾಪ್‌ಟೇಲ್ ಬಾಟಲ್‌ನೆಕ್ ಬ್ಯಾಂಡ್‌ವಿಡ್ತ್ ಮತ್ತು ಕ್ಯೂ ಮಿತಿ.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: ಏಕ-ರೇಟ್ ಅಥವಾ ದ್ವಿ-ರೇಟ್ ಟೋಕನ್ ಬಕೆಟ್, ಪ್ಯಾಕೆಟ್ ಒಲೆಶಿ ಅಥವಾ ECN ಲೇಬಲ್‌ನು ಅನುಕೂಲಿಸುತ್ತದೆ.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: ಸ್ವತಂತ್ರ ಪ್ಯಾಕೆಟ್ ಒಲೆಶಿ ಮತ್ತು Gilbert-Elliott ಬರ್ಸ್ಟ್ ಲೋಸ್.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: ಅಸ್ವಸ್ಥ ಕ್ರಮ ಮತ್ತು ಹೆಚ್ಚು-ಆವರಣ ವಳತೆ ಶಿಖರ.
- `ack_compress_span`: ಚಿಕ್ಕ ACK ಗಳನ್ನು ಸಂಯೋಜಿಸಿ.
- `blackout`, `block_udp`, `mtu`: ಲಿಂಕ್ ಕತ್ತಲೆ, UDP ಮಾತ್ರ ತಡೆ, ಪಾಥ್ MTU ಕಪ್ಪು ರಳೆ.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel ಸಕ್ರಿಯ ಕ್ಯೂ ನಿರ್ವಹಣೆ.
- `tcp_rto`: ಭರವಸೆ ಇರುವ TCP ವಾಹಕ ಪ್ಯಾಕೆಟ್ ಕಳೆದುಕೊಂಡ ನಂತರ ಮರುಕಳುಹಿಸುವ ಕಾಯುವಿಕೆ.

`SimLinkStat` ಪ್ರತಿ ದಿಕ್ಕಿನ ಸಾಗಣೆ/ಪ್ರಾಪ್ತಿ ಬೈಟ್ಸ್/ಪ್ಯಾಕೆಟ್ ಸಂಖ್ಯೆಗಳನ್ನು ಒಟ್ಟುಗೂಗಿಸುತ್ತದೆ, ಅಲ್ಲದೇ ಯಾದೃಚಿಕ, ಕ್ಯೂ, ಟೋಕನ್ ಬಕೆಟ್, NAT, MTU, CoDel, ಕಪ್ಪು ರಳೆ ಇತ್ಯಾದಿ ಪ್ಯಾಕೆಟ್ ಒಲೆಶಿ ಕಾರಣಗಳು ಮತ್ತು ECN ಲೇಬಲ್, TCP ಮರುಕಳುಹಿಸುವಿಕೆ ಲೆಕ್ಕಗಳನ್ನು ಒಳಗೊಳ್ಳುತ್ತದೆ.

### `SimNat`

`SimNat` ಅದೇ `NatType` ಪ್ರಕಾರ ಸಾಲುಬಡಿಸಲಾಗುವ ಸತ್ಯ ಸ್ಥಿತಿಯ ಗೇಟ್‌ವೇ: ಕೋನ್‌ಹೆವಿ NAT ಗೆ ಎಂಡ್‌ಪಾಯಿಂಟ್-ಸ್ವತಂತ್ರ ಮ್ಯಾಪ್ಪಿಂಗ್‌ನನ್ನು ನಿರ್ವಹಿಸುತ್ತದೆ, ಸಮ್ಮಿತೀಯ NAT ಗೆ ಉದ್ದೇಶ ಸೆಟ್‌ಉಂಟು ಪ್ರಕಾರ ಪೋರ್ಟ್‌ಗಳನ್ನು ನಿರ್ಧಿಸುತ್ತದೆ, ಮತ್ತು ಪ್ರತ್ಯೇಕವಾಗಿ ಎಂಡ್‌ಪಾಯಿಂಟ್-ಸ್ವತಂತ್ರ, ಅದ್ರೆಸ್-ಸಂಬಂಧಿತ, ಪೋರ್ಟ್-ಸಂಬಂಧಿತ ಇನ್‌ಬೌಂಡ್ ಫಿಲ್ಟರಿಂಗ್ ಅನ್ನು ಅಳವಡಿಸುತ್ತದೆ. `with_port_range` ಮ್ಯಾಪ್ಪಿಂಗ್ ಪೋರ್ಟ್ ಸ್ಪೇಸ್‌ನ್ನು ಸೀಮಿತಗೊಳಿಸಲು ಅಥವಾ ವಿಸ್ತಾರಿಸಲು ಬಳಸಬಹುದು, ಕಠೀನ ಸಮ್ಮಿತೀಯ ದೃಶ್ಯಗಳನ್ನು ರಚಿಸಲು.

### ಸೆಷನ್ ಚಾಲನೆ

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: ಒಂದು ಜೋಡಿ ಸೆಷನ್‌ನ ಸಾಗಣೆ/ಪ್ರಾಪ್ತಿ ಮತ್ತು ಟೈಮರ್‌ಗಳನ್ನು ಮುನ್ನಡೆಸುತ್ತದೆ.
- `drive_flow_li(world, flow_li, step)`: ಒಂದೇ ಸಮಯದಲ್ಲಿ ಹಲವು `SimFlow` ಗುಂಪುಗಳನ್ನು ಮುನ್ನಡೆಸುತ್ತದೆ, ಒಂದೇ ಬಾಟಲ್‌ನೆಕ್ ನೋಡ್‌ನನ್ನು ಹಂಚಿಕೊಳ್ಳುತ್ತದೆ.
- `run_pair(world, future_a, future_b, max_sim_dur)`: ವರ್ಚುವಲ್ ಸಮಯದಲ್ಲಿ ಎರಡು future ಗಳನ್ನು ಸಮರ್ಧಾನ ಲೂಪ್ ಮಾಡುತ್ತದೆ, ಪಂಚಿಂಗ್ ಇತ್ಯಾದಿ ಅಸಿಂಕ್ ಪ್ರಕ್ರಯಗಳಿಗೆ ಹೊಂದುವಂತೆ.

### ಪಂಚಿಂಗ್ ಮತ್ತು ರಿಲೇ

`world.host(node_id)` `SimPunchHost` ಅನ್ನು ಕೆರಳಿಸುತ್ತದೆ, `mpath_punch::PunchHost` ಅನ್ನು ಅಳವಡಿಸುತ್ತದೆ, ನಿಜವಾದ ಪಂಚಿಂಗ್ ಟ್ಯಾಕ್ಟಿಕ್ಸ್‌ನನ್ನು ಸಿಮುಲೇಟೆಡ್ ನೋಡ್‌ಗಳಲ್ಲಿ ಚಲಿಸುವಂತೆ ಮಾಡುತ್ತದೆ. `SimControlPair::new(world, ep_a, ep_b, one_way)` ಪ್ರಸರಣ ವಳತೆ ಇರುವ ಕಂಟ್ರೋಲ್ ಚಾನೆಲ್ ಜೋಡಿಯನ್ನು ಉತ್ಪಾದಿಸುತ್ತದೆ, ಒಂದೇ ಸಮಯದಲ್ಲಿ `ControlChannel` ಮತ್ತು `PunchSignal` ಎರಡನ್ನೂ ಅಳವಡಿಸುತ್ತದೆ.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` ಯಾವುದೇ ಲಿಂಕಿನ ಮೇಲೆ 4 ಬೈಟ್ `ChannelData` ಹೆಡರ್‌ನನ್ನು ಸೇರಿಸುತ್ತದೆ, ಚಾನೆಲ್ ಪ್ರಕಾರ ರಿಲೇ ಟ್ರಾಫಿಕ್‌ನನ್ನು ಪುನರ್ಬಳಕೆ ಮಾಡುತ್ತದೆ; `RelayQueue::push_drop_oldest` ಮತ್ತು `PushOutcome` ಮಿತಿ ಕ್ಯೂ ಮತ್ತು ಒಲೆಶಿ ತರ್ಕವನ್ನು ಒದಗಿಸುತ್ತದೆ, `ChannelDataHdr` ಹೆಡರ್ ಎನ್‌ಕೋಡಿಂಗ್/ಡಿಕೋಡಿಂಗ್‌ಗೆ ಜವಾಬುಧಾರಿ.

### ಪ್ಯಾಕೆಟ್ ಕ್ಯಾಪ್ಚರ್ ಮತ್ತು ಟ್ರೇಸ್

`PcapWriter` libpcap ಸ್ವರೂಪದಲ್ಲಿ ಬರೆಯಬಹುದು, Wireshark ಮೂಲಕ ಪರಿಶೀಲನೆಗೆ ಅನುಕೂಲ; `SimPacketTrace` ಪ್ರತಿ ಕಳುಹಿಸಲಾದ ಪ್ಯಾಕೆಟ್‌ನ ನೋಡ್, ಪ್ಯಾಕೆಟ್ ಪ್ರಕಾರ, ಸೀಕ್ವೆನ್ಸ್ ಸಂಖ್ಯೆ ಮತ್ತು ಉದ್ದವನ್ನು ದಾಖಲಿಸುತ್ತದೆ, ಒವರ್ಹೆಡ್ ಮತ್ತು FEC ಅನುಪಾತವನ್ನು ದೃಢೀಕರಿಸಲು ಬಳಸಬಹುದು.

### ಸಂಬಂಧಿತ ಕ್ರೇಟ್‌ಗಳು

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：ಪರೀಕ್ಷಿಸಲಾಗುವ sans-I/O ಸಂಭಾಷಣೆ.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：ಲಿಂಕ್ ಮತ್ತು ಬಫರ್ ಅಮೂರ್ತೀಕರಣ.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT ಪ್ರಕಾರಗಳ ವ್ಯಾಖ್ಯಾನ.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：ಸಿಮ್ಯುಲೇಟೆಡ್ ಹೋಸ್ಟ್‌ನಲ್ಲಿ ಪಂಚ್‌ಹೋಲ್ ರಾಂತ್ಯವನ್ನು ನಡೆಸುವುದು.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：ಅದೇ ಸಂಭಾಷಣೆಯ ನಿಜವಾದ ರನ್‌ಟೈಮ್‌ನಲ್ಲಿನ ಅನುಷ್ಠಾನ.
