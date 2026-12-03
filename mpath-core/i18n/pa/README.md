# ਬਹੁ-ਮਾਰਗ ਭਰੋਸੇਮੰਦ ਟਰਾਂਸਫ਼ਰ ਪ੍ਰੋਟੋਕੋਲ

`MpSession` ਇੱਕ ਬਿਨਾਂ I/O ਵਾਲਾ ਬਹੁ-ਮਾਰਗ ਭਰੋਸੇਮੰਦ ਟਰਾਂਸਫ਼ਰ ਸਟੇਟ ਮਸ਼ੀਨ ਹੈ: ਕਾਲਰ ਪ੍ਰਾਪਤ ਡੇਟਾਗਰਾਮ ਅਤੇ `Instant` ਭੇਜਦਾ ਹੈ ਅਤੇ ਮਾਰਨ-ਲਈ ਡੇਟਾਗਰਾਮ ਕੱਢਦਾ ਹੈ। ਹੈਂਡਸ਼ੇਕ, ਹਰ ਮਾਰਗ ਦੀ ਸੁਤੰਤਰ ਪੈਕੇਟ-ਨੰਬਰ ਸਪੇਸ, ਕ੍ਰਾਸ-ਮਾਰਗ ਚੋਣਵਾਂ ਰੀਟ੍ਰਾਂਸਮਿਸ਼ਨ, ਸਟ੍ਰੀਮ ਸ਼ੈਡੂਲਿੰਗ ਅਤੇ ਕੰਜੈਸ਼ਨ ਕੰਟਰੋਲ — ਸਭ ਸਟੇਟ ਮਸ਼ੀਨ ਦੇ ਅੰਦਰ ਪੂਰੇ ਹੁੰਦੇ ਹਨ।

ਉਸੇ ਸੈਸ਼ਨ ਵਿੱਚ ਸਟ੍ਰੀਮ ਅਨੁਸਾਰ `Control` / `Highspeed` / `Smooth` ਟਰਾਂਸਮਿਸ਼ਨ ਚੈਨਲ ਚੁਣੇ ਜਾ ਸਕਦੇ ਹਨ; ਹਰ ਮਾਰਗ ਹਾਈ-ਸਪੀਡ ਅਤੇ ਸਮੂਥ ਦੋ ਕੰਜੈਸ਼ਨ-ਕੰਟਰੋਲ ਚੈਨਲ ਰੱਖਦਾ ਹੈ; ਮਾਰਗ ਜੋੜੇ, ਰਿਟਾਇਰ, ਮੌਕੇ 'ਤੇ ਤਹਫ਼ਤ ਅਤੇ ਮੁੜ-ਬਾਈਡ ਕੀਤੇ ਜਾ ਸਕਦੇ ਹਨ — ਜੋ ਬਹੁ-ਨੈਟਵਰਕ-ਕਾਰਡ, ਰੋਮਿੰਗ ਅਤੇ ਫ਼ਾਲ-ਓਵੇਰ ਲਈ ਵਰਤੇ ਜਾਂਦੇ ਹਨ।

ਕੋਰ ਐਸਿੰਕਰਨਸ ਰਨਟਾਈਮ 'ਤੇ ਨਿਰਭਰ ਨਹੀਂ ਹੈ। ਵਾਇਰ ਫਾਰਮੈਟ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ਤੋਂ ਰੀਯੂਜ਼ ਹੁੰਦਾ ਹੈ, ਕੰਜੈਸ਼ਨ ਐਲਗੋਰਿਦਮ [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) ਤੋਂ ਰੀਯੂਜ਼ ਹੁੰਦਾ ਹੈ; ਐਸਿੰਕਰਨਸ ਡ੍ਰਾਈਵਰ [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ਅਤੇ [hio](https://atomgit.com/net3/hio) ਵਿੱਚ ਮਿਲਦੇ ਹਨ।

## ਪਰਫਾਰਮੈਂਸ

${ ./bench/overview.md }

## ਵਰਤੋਂ ਅਤੇ ਇੰਟਰਫੇਸ

```rust
//! ਮੈਮੋਰੀ ਲੂਪਬੈਕ ਕਵਿਊ 'ਤੇ ਦੋ ਬਿਨਾਂ-ਰਨਟਾਈਮ `MpSession` ਪੀਅਰ ਬਣਾਉਣ ਅਤੇ ਡੇਟਾ ਬਦਲਣ ਦਾ ਨਮੂਨਾ।

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // ਇਸ ਚੱਕਰ ਵਿੱਚ ਮਾਰਨ-ਲਈ ਡੇਟਾਗਰਾਮ ਕੱਢੋ, ਪੈਕੇਟ-ਦਰ-ਪੈਕੇਟ ਪੀਅਰ ਨੂੰ ਭੇਜੋ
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

  // ਸਰਵਰ ਨੇ ਸਥਾਨਕ ਪੋਰਟ ਪਹਿਲਾਂ ਸੈੱਟ ਕੀਤਾ ਹੈ, ਕਲਾਇੰਟ ਸਰਵਰ ਮਾਰਗ ਯੋਗਦਾਨ ਕਰਦਾ ਹੈ
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // ਹੈਂਡਸ਼ੇਕ ਰੋ-ਸਫ਼ਰ, ਜਦੋਂ ਤੱਕ ਦੋਵੇਂ ਪਾਸੇ Active ਵਿੱਚ ਨਹੀਂ ਆ ਜਾਂਦੇ
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // ਹਾਈ-ਸਪੀਡ ਆਰਡਰਡ ਸਟ੍ਰੀਮ ਖੋਲ੍ਹੋ, ਲਿਖੋ ਅਤੇ ਖਤਮ ਕਰੋ
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // ਪੀਅਰ ਦੀ ਰੀਕੰਸਟ੍ਰਕਸ਼ਨ ਚਲਾਓ, ਪੂਰਾ ਚੰਕ ਕੱਢੋ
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

`new(role, cfg, local_port_li, now)` ਸੈਸ਼ਨ ਬਣਾਉਂਦਾ ਹੈ; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` ਕਨੈਕਸ਼ਨ ਸਟੇਟਸ ਪੁੱਛਦੇ ਹਨ।

ਡੇਟਾ ਇੰਟਰੀ `on_datagram(path_id, &[u8], now)` ਅਤੇ ਜ਼ੀਰੋ-ਕਾਪੀ `on_datagram_bytes(path_id, Bytes, now)` ਹੈ; ਰਿਟਰਨ ਵੈਲਿਊ ਵਰਤੇ ਗਏ ਬਾਈਟ ਦੀ ਗਿਣਤੀ ਹੈ। ਡੇਟਾ ਆਉਟਪੁੱਟ `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` ਹੈ, ਜਾਂ `TxSink` ਦਾ `poll_transmit_into` ਕਾਲਰ ਦੇ ਬੱਫਰ ਪੂਲ ਵਿੱਚ ਸਥਾਨ 'ਤੇ ਲਿਖਦਾ ਹੈ। `next_timer(now)` ਅਗਲੇ ਡ੍ਰਾਈਵ ਕਰਨ ਵਾਲੇ ਸਮੇਂ ਨੂੰ ਰਿਟਰਨ ਕਰਦਾ ਹੈ।

ਸਟ੍ਰੀਮ ਇੰਟਰਫੇਸ: `open_stream(class, ordered)` ਸਟ੍ਰੀਮ ਬਣਾਉਂਦਾ ਹੈ, `queue_send` / `queue_send_or_return` ਲਿਖਦਾ ਹੈ, `finish_stream` ਟਰਾਂਸਮਿਸ਼ਨ ਖਤਮ ਕਰਦਾ ਹੈ, `poll_chunk` `Chunk { stream, data, fin }` ਕੱਢਦਾ ਹੈ, `set_stream_class` ਕਿਸੇ ਚੱਲਦੀ ਸਟ੍ਰੀਮ ਲਈ ਮੌਕੇ 'ਤੇ ਚੈਨਲ ਬਦਲ ਸਕਦਾ ਹੈ।

ਸੈਸ਼ਨ-ਲੇਵਲ ਅਨਰੇਲੀਏਬਲ ਡੇਟਾਗਰਾਮ `max_datagram_payload`, `queue_datagram` ਅਤੇ `poll_datagram` ਨਾਲ ਸੰਭਾਲੇ ਜਾਂਦੇ ਹਨ।

### ਮਾਰਗ ਪ੍ਰਬੰਧਨ

`add_path` / `add_path_with_caps` / `add_path_with_meta` ਮਾਰਗ ਜੋੜਦੇ ਹਨ ਅਤੇ ਮਾਰਗ-ਨੰਬਰ ਰਿਟਰਨ ਕਰਦੇ ਹਨ। `add_path_with_meta` ਪਤਾ-ਪਰਿਵਾਰ ਅਨੁਸਾਰ ਸ਼ੁਰੂਆਤੀ MTU ਅਤੇ ਪ੍ਰੋਬਿੰਗ-ਵੱਧ-ਤੋਂ-ਵੱਧ ਚੁਣਦਾ ਹੈ: IPv4 1340 ਬਾਈਟ ਤੋਂ ਸ਼ੁਰੂ, ਵੱਧ-ਤੋਂ-ਵੱਧ 1472; IPv6 1200 ਬਾਈਟ ਤੋਂ ਸ਼ੁਰੂ, ਵੱਧ-ਤੋਂ-ਵੱਧ 1452; ਜ਼ਿਗੰਟੇ-ਫ੍ਰੇਮ ਸੰਕੇਤ 8972 ਤੱਕ। `MAY_FRAGMENT` ਹੋਣ 'ਤੇ ਉੱਪਰ ਪ੍ਰੋਬਿੰਗ ਛੱਡ ਦਿੰਦਾ ਹੈ; ਨਾ-ਫ੍ਰੈਗਮੈਂਟੇਸ਼ਨ ਸਮਰਤਾ ਹੋਣ 'ਤੇ `on_path_emsgsize` ਜ਼ੀਰੋ RTT ਨਾਲ ਉੱਪਰਲੀ ਸੀਮਾ ਘਟਾਉਂਦਾ ਹੈ, ਫਿਰ ਪਲੇਟਫਾਰਮ ਅਤੇ ਅਰਲੀ-ਸਟੌਪ ਸਟੈਪ 'ਤੇ ਉੱਪਰ ਪ੍ਰੋਬਿੰਗ ਕਰਦਾ ਹੈ। ਛੋਟੇ ਪੈਕੇਟ ਠੀਕ ਹੋਣ ਪਰ ਵੱਡੇ ਪੈਕੇਟ ਲਗਾਤਾਰ ਖੋਏ ਜਾਣ 'ਤੇ ਬਲੈਕਹੋਲ ਦਾ ਨਿਸ਼ਚਿਆ; 1200 'ਤੇ ਘਟਾ ਕੇ 3, 8, 15, 30 ਸਕਿੰਟ ਬੈਕ-ਓਫ਼ ਨਾਲ ਦੁਬਾਰਾ ਪ੍ਰੋਬਿੰਗ।

- `add_path_at` ਨਵੀਂ ਲਿੰਕ ਨਾਲ ਰਿਟਾਇਰਡ ਸਲਾਟ ਮੌਕੇ 'ਤੇ ਲੈਂਦਾ ਹੈ, ਲਾਈਨ ਪੈਕੇਟ-ਨੰਬਰ ਸਟੇਟਸ ਰੱਖਦਾ ਹੈ।
- `retire_path` / `retire_stale_path` ਨਿਰਧਾਰਤ ਜਾਂ ਲੰਬੇ ਸਮਾਂ ਤੋਂ ਜਵਾਬ ਨਾ ਦੇਣ ਵਾਲੇ ਮਾਰਗ ਰਿਟਾਇਰ ਕਰਦੇ ਹਨ; `free_path_slot_cnt` ਵਾਪਸ-ਹੋਣਯੋਗ ਸਲਾਟ ਪੁੱਛਦਾ ਹੈ।
- `rebind_path` ਪਤਾ ਬਦਲਣ 'ਤੇ ਪੀਅਰ ਨੂੰ ਮੁੜ-ਬਾਈਡ ਕਰਦਾ ਹੈ; `find_rebind_path` ਮੁੜ-ਬਾਈਡ ਕਰਨਯੋਗ ਮਾਰਗ ਲੱਭਦਾ ਹੈ।
- `on_path_lost` ਮਾਰਗ-ਗੁਆਚਾ ਹੋਇਆ ਚਿੰਨ੍ਹ ਕਰਦਾ ਹੈ; `drain_path` ਚੱਲ-ਰਹੇ ਪੈਕੇਟ ਖਾਲੀ ਕਰਨ 'ਤੇ ਬੰਦ ਕਰਦਾ ਹੈ।
- `register_peer_addr` / `is_known_peer` ਸਵੀਕਾਰਯੋਗ ਪੀਅਰ-ਪਤਾ ਰੱਖਦੇ ਹਨ; `observed_addr` / `announce_observed_addr` NAT ਦੇਖੇ-ਗਏ ਪਤੇ ਹੱਲ ਕਰਦੇ ਹਨ।

### ਸਟ੍ਰੀਮ, ਕੰਜੈਸ਼ਨ ਅਤੇ ਡੇਟਾਗਰਾਮ

`StreamClass` ਵਿੱਚ `Control` (ਸਿਗਨਲਿੰਗ ਅਤੇ ਡਾਇਰੈਕਟਰੀ), `Highspeed` (ਫਾਰਗਰਾਊਂਡ ਬੈਚ) ਅਤੇ `Smooth` (ਬੈਕਗਰਾਊਂਡ ਅਤੇ ਲੋ-ਲੇਟੈਂਸੀ) ਹਨ; ਸ਼ੈਡੂਲਿੰਗ ਕ੍ਰਮ `Control > Highspeed > Smooth` ਹੈ, `Smooth` ਸਟਾਰਵੇਸ਼ਨ-ਪ੍ਰਤਿਰੋਧਨ ਘੱਟੋ-ਘੱਟ ਰੱਖਦਾ ਹੈ। `set_congestion_mode(mode, now)` ਸਾਰੇ ਅਭਰੋਸੇਮੰਦ ਮਾਰਗਾਂ ਲਈ `mpath-cc` ਮੋਡ ਬਦਲਦਾ ਹੈ।

`PathState` `Probe`, `Active`, `Standby`, `Draining`, `Closed` ਹੁੰਦਾ ਹੈ; `is_live` ਪਤਾ ਕਰਦਾ ਹੈ ਕਿ ਕੀ ਟ੍ਰੈਫਿਕ ਲੈਣ ਦੀ ਸਮਰੱਥਾ ਹੋਣ 'ਤੇ ਛੱਡੀ ਹੈ। `CloseReason` ਆਮ ਕਲੋਜ਼, ਟਾਈਮ-ਆਊਟ, ਗੱਭਰੂ, ਪ੍ਰੋਟੋਕੋਲ-ਗਲਤੀ, ਇੰਕਾਰ, ਵੈਰ੍ਹੈਂਸ-ਮਿਸਮੈਚ ਅਤੇ ਸੈਸ਼ਨ-ਮਿਸਮੈਚ ਵਿੱਚ ਅੰਤਰ ਕਰਦਾ ਹੈ।

### ਨਿਰੀਖਣ

`stats()` `SessionStats` ਰਿਟਰਨ ਕਰਦਾ ਹੈ, ਜਿਸ ਵਿੱਚ ਸਟੇਟਸ, ਸੈਸ਼ਨ-ਨੰਬਰ, ਮਾਰਗ-ਸੰਖਿਆ, ਸਰਗਰਮ ਮਾਰਗ-ਸੰਖਿਆ, ਵਿੰਡੋ ਅਤੇ ਚੱਲ-ਰਹੇ ਬਾਈਟ, ਡਿਲਿਵਰੀ-ਰੇਟ ਅਤੇ ਪੇਸਿੰਗ-ਰੇਟ, ਘੱਟੋ-ਘੱਟ `srtt`, ਵੱਧੋ-ਵੱਧ ਕਊ-ਡਿਲੇ, ਸਭ ਤੋਂ ਮਾੜਾ ਲਾਸ-ਰੇਟ, ਰੀਟ੍ਰਾਂਸਮਿਟ ਪੈਕੇਟ-ਸੰਖਿਆ, ਰਿਸੀਵ ਬੱਫਰ ਅਤੇ ਟਰਾਂਸਮਿਟ ਕਵਿਊ ਸ਼ਾਮਲ ਹਨ।

`path_stat_into(&mut Vec<PathStat>)` ਮਾਰਗ-ਦਰ-ਮਾਰਗ ਸਨੈਪਸ਼ਾਟ ਭਰਦਾ ਹੈ; ਫੀਲਡਾਂ ਵਿੱਚ `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu` ਸ਼ਾਮਲ ਹਨ। `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` ਏਕਾਦਿ ਮਾਨ ਪੁੱਛਣ ਲਈ ਪ੍ਰਦਾਨ ਕਰਦੇ ਹਨ।

### ਵਾਇਰ ਫਾਰਮੈਟ ਅਤੇ FEC

`wire` ਮੋਡਿਊਲ 11 ਬਾਈਟ ਪੈਕੇਟ-ਹੈਡਰ, ਕੰਪੋਜ਼ੇਬਲ ਫ੍ਰੇਮ, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` ਅਤੇ `PacketKind` ਵਰਗੇ ਟਾਈਪ ਐਕਸਪੋਰਟ ਕਰਦਾ ਹੈ; ਸੈਸ਼ਨ ਤੋਂ ਆਜ਼ਾਦ ਰਹਿ ਕੇ ਪੈਕੇਟ ਬਣਾਇਆ ਜਾਂ ਜਾਂਚਿਆ ਜਾ ਸਕਦਾ ਹੈ।

`fec` ਮੋਡਿਊਲ `FecEncoder`, `FecDecoder` ਅਤੇ `FecParityFrame` ਐਕਸਪੋਰਟ ਕਰਦਾ ਹੈ, ਜੋ ਸੈਸ਼ਨ ਤੋਂ ਬਾਹਰ ਗਰੁੱਪ-ਅਧਾਰਿਤ ਫਾਰਵਾਰਡ ਏਰਰ-ਕੋਰੈਕਸ਼ਨ ਪ੍ਰਦਾਨ ਕਰਦਾ ਹੈ; `MpConfig` ਦਾ `fec_group_len` ਅਤੇ `fec_parity_cnt` ਸੈਸ਼ਨ-ਅੰਦਰ ਡੀਫੌਲਟ ਅਨੁਪਾਤ ਨਿਯੰਤਰਿਤ ਕਰਦੇ ਹਨ।

### ਕਨਫ਼ਿਗਰੇਸ਼ਨ

| ਫੀਲਡ                               | ਡੀਫੌਲਟ ਮੁੱਲ    | ਭਾਵ                              |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | ਸ਼ੁਰੂਆਤੀ ਅਤੇ ਉੱਪਰਲੀ ਸੀਮਾ MTU     |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | ਸੈਸ਼ਨ ਵਿੰਡੋ                      |
| `path_max`                         | 32             | ਮਾਰਗ-ਉੱਪਰਲੀ ਸੀਮਾ                 |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | ਡਿਲੇ ਅਤੇ ਡਾਊਨ-ਫ੍ਰੀਕਵੈਂਸੀ ਆਕਾਰਡੀ  |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | ਕੀਪ-ਐਲਿਵ ਅਤੇ ਆਈਡਲ ਟਾਈਮ-ਆਊਟ       |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC ਗਰੁੱਪ ਅਤੇ ਪੈਰਿਟੀ ਪੈਕੇਟ-ਸੰਖਿਆ |
| `cc`                               | ਡੀਫੌਲਟ         | ਮਾਰਗ ਕੰਜੈਸ਼ਨ-ਕੰਟਰੋਲ ਕਨਫ਼ਿਗਰੇਸ਼ਨ  |

## ਪਰਫਾਰਮੈਂਸ ਮੁਲਾਂਕਣ ਵਿਆਜ਼ਾ

${ ./bench/detail.md }
