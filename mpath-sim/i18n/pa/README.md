# ਨਿਰਧਾਰਤ ਨੈੱਟਵਰਕ ਅਤੇ NAT ਇਮੂਲੇਟਰ

`mpath-sim` ਬਹੁ-ਪਥ ਪ੍ਰੋਟੋਕੋਲਾਂ ਨੂੰ ਪੂਰੀ ਤਰ੍ਹਾਂ ਮੈਮੋਰੀ ਵਿੱਚ ਚਲਾਉਂਦਾ ਹੈ: ਵਰਚੁਅਲ ਘੜੀ ਵਿਛੜੀਆਂ ਘਟਨਾਵਾਂ ਨੂੰ ਅੱਗੇ ਵਧਾਉਂਦੀ ਹੈ, 9-ਸਥਿਤੀਆਂ ਵਾਲਾ NAT ਗੇਟਵੇ ਮੈਪਿੰਗ ਅਤੇ ਫਿਲਟਰਿੰਗ ਨਿਰਧਾਰਤ ਕਰਦਾ ਹੈ, ਅਤੇ ਲਿੰਕ ਕੌਨਫਿਗਰੇਸ਼ਨ ਅਨੁਸਾਰ ਦੇਰੀ, ਪੈਕੇਟ-ਹਾਨੀ ਅਤੇ ਗਤੀ-ਸੀਮਾ ਲਾਗੂ ਕਰਦੇ ਹਨ। ਇਹੀ ਕੋਡ ਮਿਲੀਸਕਿੰਟਾਂ ਵਿੱਚ ਮਿੰਟਾਂ ਦੇ WAN ਦ੍ਰਿਸ਼ਾਂ ਨੂੰ ਚਲਾ ਸਕਦਾ ਹੈ ਅਤੇ ਨਤੀਜੇ ਦੁਬਾਰਾ ਪ੍ਰਾਪਤ ਕਰਨਯੋਗ ਹੁੰਦੇ ਹਨ।

ਇਹ ਕਿਸੇ ਅਸਲ ਨੈੱਟਵਰਕ ਕਾਰਡ ਨਾਲ ਬੰਧਿਆ ਨਹੀਂ ਹੁੰਦਾ ਅਤੇ ਨਾ ਹੀ ਅਸਿੰਕਰਨਸ ਰਨਟਾਈਮ 'ਤੇ ਨਿਰਭਰ ਕਰਦਾ ਹੈ। `SimWorld` ਰਾਹੀਂ ਨੋਡ, socket, ਲਿੰਕ ਅਤੇ ਪੰਚਿੰਗ ਹੋਸਟ ਉਪਲਬਧ ਕਰਵਾਉਂਦਾ ਹੈ, ਤਾਂ ਜੋ ਯੂਨਿਟ ਟੈਸਟ ਅਤੇ ਰਿਗ੍ਰੈਸ਼ਨ ਕੇਸ ਇਨ੍ਹਾਂ ਨੂੰ ਸਿੱਧਾ ਚਲਾ ਸਕਣ।

## ਵਰਤੋਂ ਅਤੇ ਇੰਟਰਫੇਸ

```rust
//! ਨਿਰਧਾਰਤ ਵਰਚੁਅਲ ਨੈੱਟਵਰਕ ਵਿੱਚ ਹੈਂਡਸ਼ੇਕ ਪੂਰਾ ਕਰਕੇ ਇੱਕ ਫਲੋ ਭੇਜਣ ਦਾ ਪ੍ਰਦਰਸ਼ਨ।

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // ਸਥਿਰ ਸੀਡ ਪੈਕੇਟ-ਹਾਨੀ, ਜਿੱਟਰ ਅਤੇ ਸਮਾਂ-ਕ੍ਰਮ ਨੂੰ ਪੂਰੀ ਤਰ੍ਹਾਂ ਦੁਬਾਰਾ ਪ੍ਰਾਪਤ ਕਰਨਯੋਗ ਬਣਾਉਂਦਾ ਹੈ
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

  // ਵਰਚੁਅਲ socket ਨੂੰ ਬੰਧੋ ਅਤੇ ਸਰਵਰ ਦਾ ਜਨਤਕ ਪਤਾ ਪ੍ਰਾਪਤ ਕਰੋ
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // ਹਰ ਵਾਰ ਵਰਚੁਅਲ ਸਮੇਂ ਨੂੰ 2 ms ਅੱਗੇ ਵਧਾਓ, ਜਦੋਂ ਤੱਕ ਦੋਵੇਂ ਪਾਸੇ ਹੈਂਡਸ਼ੇਕ ਪੂਰਾ ਨਾ ਕਰ ਲੈਣ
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

  // ਇੱਕ ਫਲੋ ਭੇਜੋ ਅਤੇ ਸਾਹਮਣੇ ਵਾਲੇ ਪਾਸੇ ਤੋਂ ਪੜ੍ਹੋ, ਫਿਰ FIN ਨਾਲ ਸਮਾਪਤ ਕਰੋ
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
  println!("ਵਰਚੁਅਲ ਸਮਾਂ {:?} ਵਿੱਚ {} ਬਾਈਟ ਪ੍ਰਾਪਤ ਹੋਏ", world.elapsed(), got.len());
  Ok(())
}
```

ਪੂਰਾ ਕੋਡ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs) ਵਿੱਚ ਹੈ।

### `SimWorld`

`SimWorld::new(seed)` ਇੱਕ ਕਲੋਨ ਕਰਨਯੋਗ ਵਿਸ਼ਵ ਹੈਂਡਲ ਬਣਾਉਂਦਾ ਹੈ; ਇੱਕੋ ਸੀਡ ਅਤੇ ਕਾਰਵਾਈਆਂ ਦੀ ਇੱਕੋ ਕ੍ਰਮ-ਸੂਚੀ ਇੱਕੋ ਨਤੀਜਾ ਦਿੰਦੀ ਹੈ।

- `add_node` / `add_node_with_nat`：ਨੋਡ ਅਤੇ NAT ਵਿਹਾਰ ਜੋੜਦੇ ਹਨ ਅਤੇ ਨੋਡ ID ਵਾਪਸ ਕਰਦੇ ਹਨ।
- `bind_socket` / `bind_socket_with_mtu`：ਨੋਡ 'ਤੇ ਵਰਚੁਅਲ UDP ਜਾਂ TCP socket ਬੰਧਦੇ ਹਨ।
- `node_pub_addr`：NAT ਮੈਪਿੰਗ ਤੋਂ ਬਾਅਦ ਨੋਡ ਦਾ ਜਨਤਕ ਪਤਾ ਲੈਂਦਾ ਹੈ।
- `set_node_profile` / `set_socket_profile`：ਲਿੰਕ ਪੈਰਾਮੀਟਰ ਬਦਲਦੇ ਹਨ।
- `set_blackout` / `set_socket_blackout`：ਲਿੰਕ-ਵਿਛੰਦਨ ਦੀ ਨਕਲ ਕਰਦੇ ਹਨ।
- `rebind_nat`：ਨੋਡ ਦਾ ਜਨਤਕ IP ਬਦਲਦਾ ਹੈ, ਜਿਸ ਨਾਲ ਰੋਮਿੰਗ ਦ੍ਰਿਸ਼ਾਂ ਦੀ ਨਕਲ ਕੀਤੀ ਜਾ ਸਕਦੀ ਹੈ।
- `node_stat`：ਕੁੱਲ ਭੇਜੇ/ਪ੍ਰਾਪਤ ਡਾਟੇ, ਪੈਕੇਟ-ਹਾਨੀ ਅਤੇ ECN ਗਿਣਤੀਆਂ ਪੜ੍ਹਦਾ ਹੈ।
- `now` / `elapsed` / `advance_by` / `step`：ਵਰਚੁਅਲ ਸਮੇਂ ਨੂੰ ਅੱਗੇ ਵਧਾਉਂਦੇ ਹਨ।
- `enable_pcap` / `take_pcap`、`enable_trace` / `take_trace`：ਪੈਕੇਟ-ਕੈਪਚਰ ਅਤੇ ਹਰ ਪੈਕੇਟ ਦੇ ਹੈੱਡਰ ਟ੍ਰੇਸ ਰਿਕਾਰਡ ਕਰਦੇ ਹਨ।

### `LinkProfile`

ਇੱਕ-ਦਿਸ਼ਾ ਵਾਲੇ ਲਿੰਕ ਦੀਆਂ ਭੌਤਿਕ ਅਤੇ ਆਪਰੇਟਰ-ਸੰਬੰਧੀ ਵਿਸ਼ੇਸ਼ਤਾਵਾਂ ਦਾ ਵਰਣਨ ਕਰਦਾ ਹੈ; ਡਿਫਾਲਟ ਮੁੱਲ ਇੱਕ 20 ms ਦਾ ਸਾਫ਼ ਲਿੰਕ ਹੈ：

- `prop_delay`、`jitter`：ਪ੍ਰਸਾਰਣ ਦੇਰੀ ਅਤੇ ਸਮਾਨ ਜਿੱਟਰ।
- `bw_bps`、`queue_byte_cap`：DropTail ਬੌਟਲਨੈੱਕ ਬੈਂਡਵਿਡਥ ਅਤੇ ਕਤਾਰ ਦੀ ਉੱਪਰੀ ਸੀਮਾ।
- `policer_bps`、`policer_burst_byte`、`policer_peak_bps`、`policer_peak_burst_byte`、`policer_ecn`：ਇੱਕ-ਗਤੀ ਜਾਂ ਦੋ-ਗਤੀ ਟੋਕਨ-ਬੱਕੇਟ; ਪੈਕੇਟ ਡ੍ਰੌਪ ਜਾਂ ECN ਮਾਰਕ ਕਰ ਸਕਦੇ ਹਨ।
- `loss_ppm`、`ge_enter_ppm`、`ge_stay_ppm`：ਸੁਤੰਤਰ ਪੈਕੇਟ-ਹਾਨੀ ਅਤੇ Gilbert-Elliott ਬਰਸਟ ਪੈਕੇਟ-ਹਾਨੀ।
- `reorder_ppm`、`reorder_delay`、`heavy_tail_ppm`、`heavy_tail_delay`：ਗ਼ਲਤ ਕ੍ਰਮ ਅਤੇ ਹੈਵੀ-ਟੇਲ ਦੇਰੀ ਦੇ ਉੱਚੇ ਉਛਾਲ।
- `ack_compress_span`：ਛੋਟੇ ACK ਨੂੰ ਮਿਲਾਉਂਦਾ ਹੈ।
- `blackout`、`block_udp`、`mtu`：ਲਿੰਕ-ਵਿਛੰਦਨ, ਕੇਵਲ UDP ਨੂੰ ਰੋਕਣਾ ਅਤੇ ਪਥ MTU ਬਲੈਕਹੋਲ।
- `codel_target`、`codel_interval`、`codel_ecn`：CoDel ਐਕਟਿਵ ਕਤਾਰ ਪ੍ਰਬੰਧਨ।
- `tcp_rto`：ਵਿਸ਼ਵਸਨੀਯ TCP ਟ੍ਰਾਂਸਪੋਰਟ ਵੱਲੋਂ ਪੈਕੇਟ-ਹਾਨੀ ਤੋਂ ਬਾਅਦ ਮੁੜ-ਭੇਜਣ ਦੀ ਉਡੀਕ।

`SimLinkStat` ਹਰ ਦਿਸ਼ਾ ਵਿੱਚ ਭੇਜੇ/ਪ੍ਰਾਪਤ ਬਾਈਟਾਂ/ਪੈਕੇਟਾਂ ਦੀ ਗਿਣਤੀ ਦੇ ਨਾਲ-ਨਾਲ ਯਾਦ੍ਰਿਚਛਿਕ, ਕਤਾਰ, ਟੋਕਨ-ਬੱਕੇਟ, NAT, MTU, CoDel ਅਤੇ ਬਲੈਕਹੋਲ ਕਾਰਨ ਹੋਈ ਪੈਕੇਟ-ਹਾਨੀ, ECN ਮਾਰਕ ਅਤੇ TCP ਮੁੜ-ਭੇਜਣਾਂ ਦੀ ਗਿਣਤੀ ਦਾ ਸਾਰ ਪੇਸ਼ ਕਰਦਾ ਹੈ।

### `SimNat`

`SimNat` `NatType` ਅਨੁਸਾਰ ਰੂਟ ਕਰਨ ਵਾਲਾ ਇੱਕ ਅਸਲ ਸਥਿਤੀ-ਆਧਾਰਿਤ ਗੇਟਵੇ ਹੈ：ਕੋਨਿਕਲ NAT ਲਈ ਐਂਡਪੁਆਇੰਟ-ਸੁਤੰਤਰ ਮੈਪਿੰਗ ਕਾਇਮ ਰੱਖਦਾ ਹੈ, ਸਮਮਿਤ NAT ਲਈ ਲਕਸ਼-ਟੁਪਲ ਅਨੁਸਾਰ ਪੋਰਟ ਅਲਾਟ ਕਰਦਾ ਹੈ, ਅਤੇ ਕ੍ਰਮਵਾਰ ਐਂਡਪੁਆਇੰਟ-ਸੁਤੰਤਰ, ਪਤਾ-ਸੰਬੰਧਿਤ ਅਤੇ ਪੋਰਟ-ਸੰਬੰਧਿਤ ਇਨਬਾਊਂਡ ਫਿਲਟਰਿੰਗ ਲਾਗੂ ਕਰਦਾ ਹੈ। `with_port_range` ਮੈਪਿੰਗ ਪੋਰਟ-ਸਪੇਸ ਨੂੰ ਸੰਕੁਚਿਤ ਜਾਂ ਵਿਸਤਾਰ ਸਕਦਾ ਹੈ, ਜਿਸ ਨਾਲ ਕਠੋਰ ਸਮਮਿਤ ਦ੍ਰਿਸ਼ ਬਣਾਏ ਜਾ ਸਕਦੇ ਹਨ।

### ਸੈਸ਼ਨ ਚਲਾਉਣਾ

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`：ਇੱਕ ਜੋੜੀ ਸੈਸ਼ਨਾਂ ਦੇ ਭੇਜਣ-ਪ੍ਰਾਪਤ ਕਰਨ ਅਤੇ ਟਾਈਮਰਾਂ ਨੂੰ ਅੱਗੇ ਵਧਾਉਂਦਾ ਹੈ।
- `drive_flow_li(world, flow_li, step)`：ਇੱਕੋ ਬੌਟਲਨੈੱਕ ਨੋਡ ਨੂੰ ਸਾਂਝਾ ਕਰਦੇ ਹੋਏ ਕਈ `SimFlow` ਸਮੂਹਾਂ ਨੂੰ ਇੱਕੋ ਸਮੇਂ ਅੱਗੇ ਵਧਾਉਂਦਾ ਹੈ।
- `run_pair(world, future_a, future_b, max_sim_dur)`：ਵਰਚੁਅਲ ਸਮੇਂ 'ਤੇ ਦੋ future ਨੂੰ ਸਮਾਂਤਰ ਪੋਲ ਕਰਦਾ ਹੈ ਅਤੇ ਪੰਚਿੰਗ ਵਰਗੇ ਅਸਿੰਕਰਨਸ ਪ੍ਰਕਿਰਿਆਵਾਂ ਲਈ ਢੁਕਵਾਂ ਹੈ।

### ਪੰਚਿੰਗ ਅਤੇ ਰਿਲੇਅ

`world.host(node_id)` ਇੱਕ `SimPunchHost` ਵਾਪਸ ਕਰਦਾ ਹੈ, ਜੋ `mpath_punch::PunchHost` ਨੂੰ ਲਾਗੂ ਕਰਦਾ ਹੈ ਅਤੇ ਅਸਲ ਪੰਚਿੰਗ ਰਣਨੀਤੀਆਂ ਨੂੰ ਸਿਮੂਲੇਟ ਕੀਤੇ ਨੋਡਾਂ 'ਤੇ ਚਲਾਉਣਯੋਗ ਬਣਾਉਂਦਾ ਹੈ। `SimControlPair::new(world, ep_a, ep_b, one_way)` ਪ੍ਰਸਾਰਣ ਦੇਰੀ ਵਾਲੇ ਕੰਟਰੋਲ ਚੈਨਲਾਂ ਦੀ ਇੱਕ ਜੋੜੀ ਬਣਾਉਂਦਾ ਹੈ ਅਤੇ ਇੱਕੋ ਸਮੇਂ `ControlChannel` ਅਤੇ `PunchSignal` ਨੂੰ ਲਾਗੂ ਕਰਦਾ ਹੈ।

`RelayLink::new(inner, relay_addr, peer_addr, channel)` ਕਿਸੇ ਵੀ ਲਿੰਕ 'ਤੇ 4 ਬਾਈਟ ਦਾ `ChannelData` ਹੈੱਡਰ ਜੋੜਦਾ ਹੈ ਅਤੇ ਚੈਨਲ ਅਨੁਸਾਰ ਰਿਲੇਅ ਟ੍ਰੈਫਿਕ ਨੂੰ ਮਲਟੀਪਲੈਕਸ ਕਰਦਾ ਹੈ; `RelayQueue::push_drop_oldest` ਅਤੇ `PushOutcome` ਸੀਮਿਤ ਕਤਾਰ ਅਤੇ ਡ੍ਰੌਪ ਰਣਨੀਤੀ ਪ੍ਰਦਾਨ ਕਰਦੇ ਹਨ, ਜਦਕਿ `ChannelDataHdr` ਹੈੱਡਰ ਦੀ ਐਨਕੋਡਿੰਗ ਅਤੇ ਡੀਕੋਡਿੰਗ ਸੰਭਾਲਦਾ ਹੈ।

### ਪੈਕੇਟ-ਕੈਪਚਰ ਅਤੇ ਟ੍ਰੇਸ

`PcapWriter` libpcap ਫਾਰਮੈਟ ਵਿੱਚ ਡਾਟਾ ਲਿਖ ਸਕਦਾ ਹੈ, ਜਿਸ ਨਾਲ Wireshark ਰਾਹੀਂ ਜਾਂਚ ਕਰਨੀ ਸੌਖੀ ਹੋ ਜਾਂਦੀ ਹੈ; `SimPacketTrace` ਹਰ ਭੇਜੇ ਗਏ ਪੈਕੇਟ ਦੇ ਨੋਡ, ਪੈਕੇਟ-ਕਿਸਮ, ਸੀਰੀਅਲ ਨੰਬਰ ਅਤੇ ਲੰਬਾਈ ਨੂੰ ਰਿਕਾਰਡ ਕਰਦਾ ਹੈ, ਤਾਂ ਜੋ ਐਸ਼ਿਊਰੈਂਸ ਓਵਰਹੈੱਡ ਅਤੇ FEC ਅਨੁਪਾਤ ਦੀ ਜਾਂਚ ਕੀਤੀ ਜਾ ਸਕੇ।

### ਸੰਬੰਧਿਤ crate

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：ਪਰਿਖਿਆ ਜਾਣ ਵਾਲੀ sans-I/O ਸੈਸ਼ਨ।
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：ਲਿੰਕ ਅਤੇ ਬੱਫਰ ਐਬਸਟਰੈਕਸ਼ਨ।
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT ਕਿਸਮਾਂ ਦੀਆਂ ਪਰਿਭਾਸ਼ਾਵਾਂ।
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：ਸਿਮੂਲੇਟਿਡ ਹੋਸਟ ਉੱਤੇ ਪੰਚਿੰਗ ਰਣਨੀਤੀ ਚਲਾਉਣਾ।
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：ਇੱਕੋ ਸੈਸ਼ਨ ਦਾ ਅਸਲ ਰਨਟਾਈਮ ਉੱਤੇ ਕਾਰਜਾਨਵਯਨ।
