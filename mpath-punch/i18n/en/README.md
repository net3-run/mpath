# Runtime-Agnostic NAT Hole-Punching Coordination

`mpath-punch` is responsible for establishing two paths through NAT: it exchanges both parties' NAT types and candidate addresses, selects a direct, cone, symmetric, or relay strategy, and hands off a link directly usable by the session upon successful probing; when UDP is unavailable, it can fall back to TCP simultaneous open.

The crate itself does not touch sockets or clocks; all I/O is injected through `PunchHost` and all signaling through `PunchSignal`, so the same set of strategies can run on the real `hio` runtime in [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) or in the deterministic simulator [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Usage and Interface

```rust
//! Demonstrates selecting a hole-punching strategy based on both parties' NAT types and verifying probe packets.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Cone NAT targets a predictable symmetric NAT using symmetric-side port prediction
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Probe packets are fixed at 32 bytes, carrying a magic number and a CRC32 checksum
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // The peer replies with a Pong using its own nonce
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

The full code is available at [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Strategy Selection

`select_punch_method(local, remote)` folds both parties' `NatType` into `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), then looks up the decision table to obtain a `PunchMethod`:

- `Direct`: Both sides are on public networks; connect directly.
- `Cone`: Either side is open, or both sides are cone.
- `SymToCone`: A cone-to-symmetric combination.
- `BothEasySym`: Both sides are predictable-stride symmetric NATs.
- `TcpSimOpen`: The caller selects `TcpPuncher` separately when the UDP path is unavailable; the decision table does not return this.
- `RelayOnly`: Either side is unknown or hard-symmetric; relay is the only option.

### `PunchProfile` and Candidate Addresses

`PunchProfile` carries `nat`, the predicted stride `stride`, a `nonce` for glare resolution, and up to `MAX_CANDIDATE_CNT` `Candidate` entries. A `Candidate` consists of a `LinkAddr`, a priority, and a flag indicating whether it is a reflexive address. It implements `Encode` / `Decode` and can be embedded directly into control-message payloads.

### `PunchPacket`

The fixed 32-byte probe packet is laid out as follows: after the magic and version come `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`, and the trailing 4 bytes are CRC32.

- `ping(session_token, sender_nonce, seq)` generates a probe.
- `pong(local_nonce)` generates a reply.
- `encode_to(buf)` writes into the buffer and returns the length.
- `decode_verify(pkt)` validates length, magic, version, and CRC32.

### `PunchCoordinator`

The complete flow for coordinating a single hole-punching attempt:

- `negotiate(signal, local, req_id)` exchanges `PunchProfile` entries, determines the `GlareRole` by comparing `nonce` values, and returns the remote profile, the selected method, and the role.
- `run_strategy(peer_key, role, ctx, strategy)` executes the strategy under backoff, blacklist, and symmetric-punching mutex protection, returning `Vec<PunchedPath>`.

`resolve_glare` performs deterministic glare resolution for simultaneous initiation. `PunchBackoff` applies exponential backoff based on failure count; `PunchBlacklist` temporarily bans a peer after consecutive failures; `SymPunchLock` ensures only one heavy symmetric-punching attempt runs at a time.

### Built-in Strategies

- `ConePuncher`: After exchanging candidate addresses, fires probes in both directions; suitable for cone NATs.
- `SymPuncher`: `sym_to_cone()` handles cone-vs-symmetric; `both_easy_sym()` handles two predictable symmetric NATs; internally uses `PortSpray` to spray around predicted ports.
- `TcpPuncher`: Reuses the same local port for a TCP simultaneous open and verifies the connection.

All of them implement `PunchStrategy`, providing `method`, `signal_range`, `initiate`, and `respond`, which are invoked by `PunchCoordinator`.

### `PunchHost` and `PunchSignal`

`PunchHost` abstracts I/O and the clock: buffer allocation and reclamation, UDP binding, port-pool binding, TCP simultaneous open, sleeping, current time, reflexive addresses, and TTL settings. Real implementations are found in `HioPunchHost` and `ObfsPunchHost` in `mpath-hio`; the simulated implementation is `SimPunchHost`.

`PunchSignal` only requires sending and receiving `ControlMsg`. `CtlPunchSignal` can adapt any `mpath_ctl::ControlChannel` into a signaling channel; `select2` and `Either` are used to race between two single-threaded futures without depending on `tokio` or `Send`.

### Related Crates

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT types and strides.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): Control messages and signaling channels.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Link and address abstractions.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): Real socket host.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): Deterministic host and NAT simulation.
