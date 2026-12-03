# Multipath Reliable Transport Protocol

`MpSession` is an I/O-free multipath reliable transport state machine: the caller feeds in received datagrams along with an `Instant` and retrieves outbound datagrams. Handshaking, per-path independent packet number spaces, cross-path selective retransmission, stream scheduling, and congestion control are all handled within the state machine.

Within a session, streams can select a `Control` / `Highspeed` / `Smooth` send channel; each path maintains two congestion control channels, high-speed and smooth. Paths can be appended, retired, taken over in place, and rebound, supporting multi-NIC, roaming, and failover.

The core does not depend on an async runtime. The wire format is reused from [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); congestion algorithms are reused from [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc); for async drivers, see [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) and [hio](https://atomgit.com/net3/hio).

## Performance

${ ./bench/overview.md }

## Usage and Interfaces

```rust
//! Demonstrates establishing two runtime-free `MpSession` peers over an in-memory loopback queue and exchanging data.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Retrieve this round's outbound datagrams and pass each to the peer
  let mut q = VecDeque::new();
  src.poll_transmit(now, &mut |_, buf| {
    q.push_back(buf.to_vec());
    buf.len()
  });
  while let Some(pkt) = q.pop_front() {
    if dst.path_cnt() == 0 && (dst.role() == Role::Server || dst.is_known_peer(src_addr)) {
      let _ = dst.add_path_with_caps(0, src_addr, LinkCaps::NONE, now);
    }
    let _ = dst.on_datagram(0, &pkt, now);
  }
}

fn main() -> aok::Result<()> {
  let mut now = Instant::now();
  let cli_addr = LinkAddr::loopback_v4(40001);
  let srv_addr = LinkAddr::loopback_v4(40002);

  // The server presets its local port; the client actively adds the server's path
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Perform the round-trip handshake until both sides enter Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Open a high-speed ordered stream, write, and finish
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Drive peer reassembly and retrieve the complete chunk
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if let Some(chunk) = server.poll_chunk() {
      assert_eq!(chunk.data.as_ref(), b"hello mp");
      break;
    }
    now += Duration::from_millis(2);
  }

  client.close(CloseReason::Normal, now);
  pump(&mut client, &mut server, cli_addr, now);
  Ok(())
}
```

### `MpSession`

`new(role, cfg, local_port_li, now)` creates a session; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, and `peer_mtu` query connection state.

The data ingress is `on_datagram(path_id, &[u8], now)` and the zero-copy `on_datagram_bytes(path_id, Bytes, now)`, both returning the number of bytes consumed. The data egress is `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, or `poll_transmit_into` on `TxSink` to write in place into the caller's buffer pool. `next_timer(now)` returns the next moment a timer needs to be serviced.

Stream interface: `open_stream(class, ordered)` creates a stream; `queue_send` / `queue_send_or_return` write data; `finish_stream` ends sending; `poll_chunk` retrieves `Chunk { stream, data, fin }`; `set_stream_class` can switch an active stream's channel in place.

Session-level unreliable datagrams are handled by `max_datagram_payload`, `queue_datagram`, and `poll_datagram`.

### Path Management

`add_path` / `add_path_with_caps` / `add_path_with_meta` append a path and return its path number. `add_path_with_meta` selects the initial MTU and probe ceiling by address family: IPv4 starts at 1,340 bytes with a ceiling of 1,472; IPv6 starts at 1,200 bytes with a ceiling of 1,452; jumbo-frame hints may reach 8,972. When `MAY_FRAGMENT` is set, upward probing is skipped; when fragmentation is not supported, `on_path_emsgsize` narrows the upper bound zero-RTT, then probes upward using the local baseline and early-stop step sizes. If small packets pass but large ones are lost consecutively, a black hole is detected; the MTU drops back to 1,200 and re-probes with backoff at 3, 8, 15, and 30 seconds.

- `add_path_at` takes over a retired slot in place with a new link, preserving the line packet-number state.
- `retire_path` / `retire_stale_path` retire a specified or long-unresponsive path; `free_path_slot_cnt` queries reclaimable slots.
- `rebind_path` rebinds the peer after an address change; `find_rebind_path` locates a path that can be rebound.
- `on_path_lost` marks a path as lost; `drain_path` closes it after draining in-flight packets.
- `register_peer_addr` / `is_known_peer` maintain acceptable peer addresses; `observed_addr` / `announce_observed_addr` handle NAT-observed addresses.

### Streams, Congestion, and Datagrams

`StreamClass` provides `Control` (signaling and directory), `Highspeed` (foreground bulk), and `Smooth` (background and low-latency); the scheduling order is `Control > Highspeed > Smooth`, with `Smooth` retaining a starvation-prevention floor. `set_congestion_mode(mode, now)` switches the `mpath-cc` mode for all non-reliable paths.

`PathState` is one of `Probe`, `Active`, `Standby`, `Draining`, or `Closed`; `is_live` determines whether the path can still carry traffic. `CloseReason` distinguishes normal close, timeout, busy, protocol error, rejection, version mismatch, and session mismatch.

### Observability

`stats()` returns `SessionStats`, including state, session ID, path count, active path count, window and in-flight bytes, delivery rate and pacing rate, minimum `srtt`, maximum queuing delay, worst-case loss rate, retransmitted packet count, receive buffer, and send queue.

`path_stat_into(&mut Vec<PathStat>)` populates per-path snapshots with fields `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, and `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, and `path_rx_byte` provide individual lookups.

### Wire Format and FEC

The `wire` module exports the 11-byte packet header, composable frames, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason`, and `PacketKind` types, allowing packets to be constructed or inspected outside a session.

The `fec` module exports `FecEncoder`, `FecDecoder`, and `FecParityFrame`, providing group-level forward error correction outside a session; `MpConfig`'s `fec_group_len` and `fec_parity_cnt` control the default ratio within a session.

### Configuration

| Field                              | Default        | Meaning                           |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | Initial and max MTU               |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | Session window                    |
| `path_max`                         | 32             | Path limit                        |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | ACK delay and throttling          |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | Keepalive and idle timeout        |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC group and parity packet count |
| `cc`                               | default        | Path congestion control config    |

## Performance Benchmark Details

${ ./bench/detail.md }
