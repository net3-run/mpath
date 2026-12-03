# ಬಹು-ಮಾರ್ಗದ ವಿಶ್ವಸನೀಯ ಸಾಗಣೆ ಪ್ರೋಟೋಕಾಲ್

`MpSession` ನೋ I/O ಇಲ್ಲದ ಬಹು-ಮಾರ್ಗದ ವಿಶ್ವಸನೀಯ ಸಾಗಣೆ ಸ್ಥಿತಿ ಯಂತ್ರ: ಕರೆಯುವವರು ಸ್ವೀಕರಿಸಿದ ಡೇಟಾಗ್ರಾಂ ಮತ್ತು `Instant` ಅನ್ನು ಆದಾಳಿಸಿ, ಕಳುಹಿಸಬೇಕಾದ ಡೇಟಾಗ್ರಾಂಗಳನ್ನು ಹೊರತೆಗೆಯುತ್ತಾರೆ. ಹಸ್ತಗೂಡು, ಪ್ರತಿ ಮಾರ್ಗದ ಸ್ವತಂತ್ರ ಪ್ಯಾಕೆಟ್ ಸಂಖ್ಯೆ ವ್ಯಾಪ್ತಿ, ಮಾರ್ಗ-ಅಂತರ ಆಯ್ಕೆ ಮರುಕಳಿಕೆ, ಪ್ರವಾಹ ಸಂಸ್ಕರಣೆ ಮತ್ತು ಸಂಕೇಟನ ನಿಯಂತ್ರಣ — ಎಲ್ಲವೂ ಸ್ಥಿತಿ ಯಂತ್ರದೊಳಗೆ ಪೂರ್ಣಗೊಳ್ಳುತ್ತವೆ.

ಒಂದೇ ಸಂಭಾಷಣೆಯಲ್ಲಿ ಪ್ರವಾಹವಾರ್ಗ `Control` / `Highspeed` / `Smooth` ಕಳಪ್ಪ ತಾಣ ಆಯ್ಕೆ ಮಾಡಬಹುದು, ಪ್ರತಿ ಮಾರ್ಗಕ್ಕೆ ಉನ್ನತ ವೇಗದ ಮತ್ತು ಸಮರ್ಥ ಎರಡು ಸಂಕೇಟನ ನಿಯಂತ್ರಣ ತಾಣ ನಿರ್ವಹಿಸಲಾಗುತ್ತದೆ; ಮಾರ್ಗಗಳನ್ನು ಸೇರಿಸಬಹುದು, ನಿವೃತ್ತಗೊಳಿಸಬಹುದು, ಜಾಗದಲ್ಲಿ ಹಸ್ತಾಂತರಿಸಬಹುದು ಮತ್ತು ಮರುಬಂಧಿಸಬಹುದು — ಅನೇಕ ನೆಟ್‌ವರ್ಕ್ ಅಡಿ, ರೋಮ್ ಮತ್ತು ದೋಷ ಬದಲಾವಣೆಗಳಿಗೆ.

ಮೂಲಭೂತ ಭಾಗ ಅಸಿಂಕ್ರೊನಸ್ ರನ್‌ಟೈಮ್‌ಗೆ ಅವಲಂಬಿತವಿಲ್ಲ. ರೇಖಾ ಸ್ವರೂಪ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ಮರುಬಳಕೆ ಮಾಡುತ್ತದೆ, ಸಂಕೇಟನ ವಿಧಾನ [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) ಮರುಬಳಕೆ ಮಾಡುತ್ತದೆ, ಅಸಿಂಕ್ರೊನಸ್ ಚಾಲನೆ [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ಮತ್ತು [hio](https://atomgit.com/net3/hio) ಗೆ ನೋಡಿ.

## ಪ್ರದರ್ಶನ

${ ./bench/overview.md }

## ಬಳಕೆ ಮತ್ತು ಇಂಟರ್‌ಫೇಸ್

```rust
//! ವಿನ್ಯಾಸ: ಮೆಮೊರಿ ಲೂಪ್‌ಬ್ಯಾಕ್ ಕ್ಯೂಮ್ ಮೇಲೆ ಎರಡು ರನ್‌ಟೈಮ್ ಇಲ್ಲದ `MpSession` ಪರ್ಯಾಲಕಗಳನ್ನು ಸ್ಥಾಪಿಸಿ, ಡೇಟಾ ವಿನಿಮಯ ಮಾಡುವುದು.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // ಈ ಪರ್ಯಾಲಕದ ಕಳುಹಿಸಬೇಕಾದ ಡೇಟಾಗ್ರಾಂಗಳನ್ನು ಹೊರತೆಗೆದು, ಪ್ರತಿ ಪ್ಯಾಕೆಟ್‌ವನ್ನು ಪರ್ಯಾಲಕಕ್ಕೆ ಕಳುಹಿಸಿ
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

  // ಸರ್ವರ್ ಪ್ರತ್ಯೆಳುಕದಲ್ಲಿ ಸ್ಥಳೀಯ ಪೋರ್ಟ್ ಸೆಟ್ ಮಾಡಿ, ಕ್ಲೈಂಟ್ ಸಕ್ರಿಯವಾಗಿ ಸರ್ವರ್ ಮಾರ್ಗ ಸೇರಿಸಿ
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // ಆರ್‌ಟ್ರಿಪ್ ಹಸ್ತಗೂಡು, ಎರಡೂ ಬದಿಗಳು Active ಆಗುವವರವರೆಗೆ
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // ಉನ್ನತ ವೇಗದ ಕ್ರಮಿತ ಪ್ರವಾಹ ತೆರೆ, ರೈಟ್ ಮಾಡಿ ಮುಚ್ಚಿ
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // ಪರ್ಯಾಲಕ ಮರುಜೋಡಣೆ ಚಾಲಿಸಿ, ಪೂರ್ಣ ಚಂಕ್ ಹೊರತೆಗೆಯಿರಿ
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

`new(role, cfg, local_port_li, now)` ಸಂಭಾಷಣೆ ಸ್ಥಾಪಿಸುತ್ತದೆ; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` ಸಂಪರ್ಕ ಸ್ಥಿತಿ ಪರಿಶೀಲಿಸುತ್ತವೆ.

ಡೇಟಾ ಪ್ರವೇಶ `on_datagram(path_id, &[u8], now)` ಮತ್ತು ಶೂನ್ಯ-ಕಾಪಿಯ `on_datagram_bytes(path_id, Bytes, now)`, ವಾಪಸಿಸುವ ಮೌಲ್ಯ ಬಳಕೆಯಾದ ಬೈಟ್ ಸಂಖ್ಯೆ. ಡೇಟಾ ನಿರ್ಗಮನ `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` ಅಥವಾ `TxSink` ನ `poll_transmit_into` ಜಾಗದಲ್ಲಿ ಕರೆಯುವವರ ಬಫರ್ ಪೂಲ್‌ಗೆ ರೈಟ್ ಮಾಡುತ್ತದೆ. `next_timer(now)` ಮುಂದಿನ ಚಾಲನೆ ಅಗತ್ಯ ಸಮಯವನ್ನು ವಾಪಸಿಸುತ್ತದೆ.

ಪ್ರವಾಹ ಇಂಟರ್‌ಫೇಸ್: `open_stream(class, ordered)` ಪ್ರವಾಹ ಸ್ಥಾಪಿಸುತ್ತದೆ, `queue_send` / `queue_send_or_return` ರೈಟ್ ಮಾಡುತ್ತದೆ, `finish_stream` ಕಳಪ್ಪ ಮುಗಿಸುತ್ತದೆ, `poll_chunk` `Chunk { stream, data, fin }` ಹೊರತೆಗೆಯುತ್ತದೆ, `set_stream_class` ಸಕ್ರಿಯ ಪ್ರವಾಹದ ತಾಣವನ್ನು ಜಾಗದಲ್ಲಿ ಬದಲಾಯಿಸಬಹುದು.

ಸಂಭಾಷಣೆ-ಮಟ್ಟದ ವಿಶ್ವಸನೀಯ-ಅಲ್ಲದ ಡೇಟಾಗ್ರಾಂ `max_datagram_payload`, `queue_datagram` ಮತ್ತು `poll_datagram` ಮೂಲಕ ನಿರ್ವಹಿಸಲಾಗುತ್ತದೆ.

### ಮಾರ್ಗ ನಿರ್ವಹಣೆ

`add_path` / `add_path_with_caps` / `add_path_with_meta` ಮಾರ್ಗ ಸೇರಿಸಿ ಮಾರ್ಗ ಸಂಖ್ಯೆ ವಾಪಸಿಸುತ್ತದೆ. `add_path_with_meta` ಐದಿ-ಪರಿವರ್ತಿ ಆಧಾರದ ಮೇಲೆ ಆರಂಭಿಕ MTU ಮತ್ತು ಪೋಕೆ ಮಿತಿ ಆಯ್ಕೆ ಮಾಡುತ್ತದೆ: IPv4 1340 ಬೈಟ್‌ನಿಂದ ಆರಂಭ, ಮಿತಿ 1472; IPv6 1200 ಬೈಟ್‌ನಿಂದ ಆರಂಭ, ಮಿತಿ 1452; ಜೈಂಟ್-ಫ್ರೇಮ್ ಸೂಚನೆ 8972 ವರೆಗೆ. `MAY_FRAGMENT` ಇದ್ದಾಗ ಮೇಲಕ್ಕೆ ಪೋಕೆ ತಳ್ಳುತ್ತದೆ; ಭಾಗೀಕರಣ ಬೆಂಬಲವಿದ್ದರೆ `on_path_emsgsize` ಶೂನ್ಯ RTT ಮಿತಿಯನ್ನು ಕೆಳಕ್ಕೆ ಕಡಿತ ಮಾಡುತ್ತದೆ, ನಂತರ ಹಂತ ಮತ್ತು ಆರಂಭಿಕ-ನಿಲುಕಿ ಹಂತಗಳಲ್ಲಿ ಮೇಲಕ್ಕೆ ಪೋಕೆ ಮಾಡುತ್ತದೆ. ಚಿಕ್ಕ ಪ್ಯಾಕೆಟ್ ಸರಳವಾಗಿ ಆದರೆ ದೊಡ್ಡ ಪ್ಯಾಕೆಟ್ ಏಕಸಾಲಿನ ಕಳೆದುಹೋದರೆ ಕಪ್ಪು ಕುಳಕ್ಕೆ ನಿರ್ಣಯಿಸಲಾಗುತ್ತದೆ, 1200 ಕಡಿತಗೊಳಿಸಿ ನಂತರ 3, 8, 15, 30 ಸೆಕೆಂಡ್ ಬ್ಯಾಕ್-ಆಫ್‌ನಲ್ಲಿ ಮರುಪೋಕೆ ಮಾಡಲಾಗುತ್ತದೆ.

- `add_path_at` ಹೊಸ ಲಿಂಕ್‌ನಿಂದ ನಿವೃತ್ತ ಸ್ಲಾಟ್‌ವನ್ನು ಜಾಗದಲ್ಲಿ ಹಸ್ತಾಂತರಿಸಿ, ಲೈನ್ ಪ್ಯಾಕೆಟ್ ಸಂಖ್ಯೆ ಸ್ಥಿತಿಯನ್ನು ಸಂರಕ್ಷಿಸುತ್ತದೆ.
- `retire_path` / `retire_stale_path` ನಿರ್ದಿಷ್ಟ ಅಥವಾ ದೀರ್ಘಕಾಲದ ಅಪ್ರತಿಕ್ರಿಯೆ ಮಾರ್ಗ ನಿವೃತ್ತಗೊಳಿಸುತ್ತದೆ, `free_path_slot_cnt` ಮರುಬಳಕೆ ಸಾಧ್ಯ ಸ್ಲಾಟ್‌ಗಳನ್ನು ಪರಿಶೀಲಿಸುತ್ತದೆ.
- `rebind_path` ವಿಳಾಸ ಬದಲಾವಣೆಯ ನಂತರ ಪರ್ಯಾಲಕವನ್ನು ಮರುಬಂಧಿಸುತ್ತದೆ, `find_rebind_path` ಮರುಬಂಧಿಸಬಹುದಾದ ಮಾರ್ಗ ಕಂಡುಹಿಡಿಯುತ್ತದೆ.
- `on_path_lost` ಮಾರ್ಗ ಕಳೆದುಹೋಗಿದೆ ಎಂದು ಗುರುತಿಸುತ್ತದೆ, `drain_path` ಪ್ರಯೋಗಾತ್ಮಕ ಪ್ಯಾಕೆಟ್ಗಳನ್ನು ತೆರವುಗೊಳಿಸಿದ ನಂತರ ಮುಚ್ಚುತ್ತದೆ.
- `register_peer_addr` / `is_known_peer` ಸ್ವೀಕರಿಸಬಹುದಾದ ಪರ್ಯಾಲಕ ವಿಳಾಸಗಳನ್ನು ನಿರ್ವಹಿಸುತ್ತದೆ, `observed_addr` / `announce_observed_addr` NAT ನೋಬ್ಸರ್ವ್ಡ್ ವಿಳಾಸವನ್ನು ನಿರ್ವಹಿಸುತ್ತದೆ.

### ಪ್ರವಾಹ, ಸಂಕೇಟನ ಮತ್ತು ಡೇಟಾಗ್ರಾಂ

`StreamClass` `Control` (ಸಂಕೇತ ಮತ್ತು ಕಾಟಲಾಗ್), `Highspeed` (ಮುಂಭಾಗದ ಬ್ಯಾಚ್‌) ಮತ್ತು `Smooth` (ಹಿಂಬಡಿಗೆ ಮತ್ತು ಕಡಿಮೆ ಡೆಲೇ) ಎಂದು ವಿಂಗಡಿಸಲಾಗಿದೆ; ಸಂಸ್ಕರಣೆ ಕ್ರಮ `Control > Highspeed > Smooth`, `Smooth` ಹುಂಗರುಗೊಳ್ಳದ ಕೆಳಮಿತಿ ಉಳಿಸಿಕೊಳ್ಳುತ್ತದೆ. `set_congestion_mode(mode, now)` ಎಲ್ಲಾ ವಿಶ್ವಸನೀಯ-ಅಲ್ಲದ ಮಾರ್ಗಗಳಿಗೆ `mpath-cc` ಮೋಡ್ ಬದಲಾಯಿಸುತ್ತದೆ.

`PathState` `Probe`, `Active`, `Standby`, `Draining`, `Closed` ಎಂದು ಇರುತ್ತದೆ, `is_live` ಇನ್ನೂ ಟ್ರಾಫಿಕ್ ಕೊಡಬಹುದೇ ಎಂದು ನಿರ್ಧರಿಸುತ್ತದೆ. `CloseReason` ಸಾಮಾನ್ಯ ಮುಚ್ಚುವಿಕೆ, ಸಮಯ ಮಿತಿ, ಜೆಮ್ಸ್, ಪ್ರೋಟೋಕಾಲ್ ದೋಷ, ನಿರಾಕರಣೆ, ಆವೃತ್ತಿ ಅನುಗತ ಅಲ್ಲ, ಸಂಭಾಷಣೆ ಅನುಗತ ಅಲ್ಲ ಇತ್ಯಾದಿಗಳನ್ನು ಪ್ರತ್ಯೇಕಿಸುತ್ತದೆ.

### ಮುಂಸೂಚನೆ

`stats()` `SessionStats` ವಾಪಸಿಸುತ್ತದೆ, ಇದರಲ್ಲಿ ಸ್ಥಿತಿ, ಸಂಭಾಷಣೆ ಸಂಖ್ಯೆ, ಮಾರ್ಗ ಸಂಖ್ಯೆ, ಸಕ್ರಿಯ ಮಾರ್ಗ ಸಂಖ್ಯೆ, ವಿಂಡೋ ಮತ್ತು ಪ್ರಯೋಗಾತ್ಮಕ ಬೈಟ್‌ಗಳು, ವಿತರಣ ವೇಗ ಮತ್ತು ಪೇಸಿಂಗ್ ವೇಗ, ಕನಿಷ್ಠ `srtt`, ಗರಿಷ್ಠ ಕ್ಯೂ ಇಳಿತ, ಕೆಟ್ಟ ಕಳೆದುಹೋಗುವಿಕೆ ದರ, ಮರುಕಳಿಕೆ ಪ್ಯಾಕೆಟ್ ಸಂಖ್ಯೆ, ಸ್ವೀಕರಣಾ ಬಫರ್ ಮತ್ತು ಕಳಪ್ಪ ಕೋ ಕ್ಯೂಮ್ ಒಳಗೊಂಡಿವೆ.

`path_stat_into(&mut Vec<PathStat>)` ಪ್ರತಿ-ಮಾರ್ಗ ಸ್ನಾಪ್‌ಶಾಟ್ ತುಂಬಿಸುತ್ತದೆ, ಅಂಶಗಳು `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu` ಒಳಗೊಂಡಿವೆ. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` ಏಕಾಂಶ ಪರಿಶೀಲನೆ ಒದಗಿಸುತ್ತವೆ.

### ರೇಖಾ ಸ್ವರೂಪ ಮತ್ತು FEC

`wire` ಮಾಡ್ಯೂಲ್ 11 ಬೈಟ್ ಪ್ಯಾಕೆಟ್ ಹೆಡರ್, ಸಂಯೋಜಿಸಬಹುದಾದ ಫ್ರೇಮ್, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` ಮತ್ತು `PacketKind` ಒಳಗೊಂಡಂತೆ ರೀತಿಗಳನ್ನು ರಫ್ತು ಮಾಡುತ್ತದೆ, ಸಂಭಾಷಣೆ ಇಲ್ಲದೆ ಪ್ಯಾಕೆಟ್ ರಚಿಸಲು ಅಥವಾ ಪರಿಶೀಲಿಸಲು ಬಳಕೆ.

`fec` ಮಾಡ್ಯೂಲ್ `FecEncoder`, `FecDecoder` ಮತ್ತು `FecParityFrame` ರಫ್ತು ಮಾಡುತ್ತದೆ, ಸಂಭಾಷಣೆಯ ಹೊರಗೆ ಗುಂಪು ಮುಂಚಿತ ಮುಂಗಾಸಿ ಒದಗಿಸುತ್ತದೆ; `MpConfig` ನ `fec_group_len` ಮತ್ತು `fec_parity_cnt` ಸಂಭಾಷಣೆಯ ಒಳಗಿನ ಡಿಫಾಲ್ಟ್ ಅನುಪಾತ ನಿಯಂತ್ರಿಸುತ್ತವೆ.

### ಸಂಯೋಜನೆ

| ಅಂಶ                                | ಡಿಫಾಲ್ಟ್       | ಅರ್ಥ                                     |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | ಆರಂಭಿಕ ಮತ್ತು ಮಿತಿ MTU                    |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | ಸಂಭಾಷಣೆ ವಿಂಡೋ                            |
| `path_max`                         | 32             | ಮಾರ್ಗ ಮಿತಿ                               |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | ವಿಳಂಬ ಮತ್ತು ಕಡಿಮೆ-ಆವೃತ್ತಿ ದೃಢೀಕರಣ        |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | ನಿರಾಂಧ್ಗ ಮತ್ತು ನಿರ್ಬಲ ಸಮಯ ಮಿತಿ           |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC ಗುಂಪು ಮತ್ತು ಪ್ಯಾರಿಟಿ ಪ್ಯಾಕೆಟ್ ಸಂಖ್ಯೆ |
| `cc`                               | ಡಿಫಾಲ್ಟ್       | ಮಾರ್ಗ ಸಂಕೇಟನ ನಿಯಂತ್ರಣ ಸಂಯೋಜನೆ            |

## ಪ್ರದರ್ಶನ ಮೌಲ್ಯಮಾಪನ ವಿವರ

${ ./bench/detail.md }
