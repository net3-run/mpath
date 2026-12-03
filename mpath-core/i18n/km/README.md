# ពិធីសាស្ត្របញ្ជូនទិន្នន័យដែលអាចទុកចិត្តបានតាមផ្លូវច្រើន

`MpSession` ជា state machine បញ្ជូនទិន្នន័យដែលអាចទុកចិត្តបានតាមផ្លូវច្រើន ដោយគ្មាន I/O: អ្នកហៅបញ្ចូន datagram ដែលទទួលបាន និង `Instant` ចូល ហើយដក datagram ដែលរង់ចាំបញ្ជូន។ ការ handshake, តំបន់លេខក្តុំឯករាជ្យសម្រាប់ផ្លូវនីមួយៗ, ការ retransmit ជាមុខឆ្លងផ្លូវ, ការរៀបចំ flow និងការគ្រប់គ្រង congestion ត្រូវបានបំពេញក្នុង state machine។

ក្នុង session ដដែល អាចជ្រើសរើស channel បញ្ជូន `Control` / `Highspeed` / `Smooth` តាម flow ផ្លូវនីមួយៗរក្សា channel គ្រប់គ្រង congestion ពីរគឺ ល្បឿនខ្ពស់ និងស្មើរវ័យ; ផ្លូវអាចបន្ថែម, លុបចេញ, ទទួលយក in-place ឬ rebind សម្រាប់ network card ច្រើន, roaming និងការប្តូរពេលខូច។

ផ្នែកស្នូលមិនអាស្រ័យលើ async runtime។ ទម្រង់ខ្សែប្រើ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ឡើងវិញ, វិធីសាស្ត្រ congestion ប្រើ [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) ឡើងវិញ, async driver សូមមើល [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) និង [hio](https://atomgit.com/net3/hio)។

## អានភាព

${ ./bench/overview.md }

## ការប្រើប្រាស់ និង interface

```rust
//! បង្ហាញការបង្កើត `MpSession` ពីរ ដែលគ្មាន runtime លើ in-memory loopback queue ហើយប្តូរទិន្នន័យ។

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // ដក datagram ដែលរង់ចាំបញ្ជូនក្នុងជុំនេះ បញ្ជូនជាជាក់លាក់ដល់ភាគីឈមខាងមុខ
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

  // ភាគី server កំណត់ local port ជាមុខ ភាគី client បន្ថែមផ្លូវ server ដោយសកម្ម
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // ការ handshake រវាង រហូតដល់ភាគីទាំងពីរចូលក្នុង Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // បើក flow ល្បឿនខ្ពស់ដែលមានលំដាប់ ដាក់សរសេរ ហើយបញ្ចប់
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // បញ្ជាភាគីឈមខាងមុខ reassemble ដក chunk ពេញលេញ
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

`new(role, cfg, local_port_li, now)` បង្កើត session; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` ស្វែងរកស្ថានភាពតភ្ជាប់។

ច្រកទិន្នន័យចូលគឺ `on_datagram(path_id, &[u8], now)` និង zero-copy របស់ `on_datagram_bytes(path_id, Bytes, now)` តម្លៃចម្លើយជាចំនួន bytes ដែលប្រើ។ ច្រកទិន្នន័យចេញគឺ `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` ឬប្រើ `poll_transmit_into` របស់ `TxSink` សរសេរ in-place ទៅ buffer pool របស់អ្នកហៅ។ `next_timer(now)` ត្រឡប់ពេលដែលត្រូវបញ្ជាបន្ទាប់។

Interface flow: `open_stream(class, ordered)` បង្កើត flow, `queue_send` / `queue_send_or_return` ដាក់សរសេរ, `finish_stream` បញ្ចប់ការបញ្ជូន, `poll_chunk` ដក `Chunk { stream, data, fin }`, `set_stream_class` អាចប្តូរ channel in-place សម្រាប់ flow កំពុងសកម្ម។

Datagram មិនអាចទុកចិត្តបានកម្រិត session ត្រូវបានដំណើរការដោយ `max_datagram_payload`, `queue_datagram` និង `poll_datagram`។

### ការគ្រប់គ្រងផ្លូវ

`add_path` / `add_path_with_caps` / `add_path_with_meta` បន្ថែមផ្លូវ ហើយត្រឡប់លេខផ្លូវ។ `add_path_with_meta` ជ្រើសរើស MTU ដើម និងដែនខាងលើសម្រាប់ការ probe តាម address family: IPv4 ចាប់ពី 1340 bytes, ដែន 1472, IPv6 ចាប់ពី 1200 bytes, ដែន 1452, Jumbo frame hint អាចទៅដល់ 8972។ បើមាន `MAY_FRAGMENT` ឆ្លងកាត់ការ probe ឡើង; បើគាំទ្រមិន fragment ដោយ `on_path_emsgsize` បង្រួមដែនខាងលើ ដោយ RTT សូន្យ រួចប្រើ step តាម ទីស្ថាន និង early-stop probe ឡើង។ បើ packet តូចធម្មតា ប៉ុន្តែ packet ធំបាត់បង់ជាប់គ្នា កំណត់ថាជា blackhole, ចុះទៅ 1200 រួច backoff 3, 8, 15, 30 វិនាទី probe ឡើងវិញ។

- `add_path_at` ប្រើ link ថ្មីទទួលយក slot ដែលបាន retire in-place រក្សាស្ថានភាពលេខក្តុំ line។
- `retire_path` / `retire_stale_path` retire ផ្លូវដែលបានកំណត់ ឬផ្លូវដែលមិនឆ្លើយតបរយៈពេលយូរ, `free_path_slot_cnt` ស្វែងរក slot ដែលអាច recycle បាន។
- `rebind_path` rebind peer បន្ទាប់ពី address ប្តូរ, `find_rebind_path` ស្វែងរកផ្លូវដែលអាច rebind បាន។
- `on_path_lost` ដាក់ label ផ្លូវបាត់, `drain_path` បិទបន្ទាប់ពីសម្អាតក្តុំកំពុង in-flight ចេញ។
- `register_peer_addr` / `is_known_peer` គ្រប់គ្រង peer address ដែលអាចទទួលបាន, `observed_addr` / `announce_observed_addr` ដំណើរការ NAT observed address។

### Flow, Congestion និង Datagram

`StreamClass` ចែក `Control` (signaling និង catalog), `Highspeed` (foreground bulk) និង `Smooth` (background និង low latency); លំដាប់ scheduling គឺ `Control > Highspeed > Smooth`, `Smooth` រក្សា floor ការពារ starvation។ `set_congestion_mode(mode, now)` ប្តូរ mode `mpath-cc` សម្រាប់ផ្លូវមិន reliable ទាំងអស់។

`PathState` គឺ `Probe`, `Active`, `Standby`, `Draining`, `Closed`, `is_live` វិនិច្ឆ័យថាតើនៅតែអាចដ្ឋាន traffic បានទេ។ `CloseReason` អត្ថបទបិទធម្មតា, timeout, ប្រកបដោយចល័ត, កំហុស protocol, reject, version មិនត្រូវគ្នា និង session មិនត្រូវគ្នា ជាដើម។

### ការសង្កេត

`stats()` ត្រឡប់ `SessionStats` រួមមាន ស្ថានភាព, លេខ session, ចំនួនផ្លូវ, ចំនួនផ្លូវសកម្ម, window និង bytes in-flight, អត្រា delivery និង pacing អត្រា, `srtt` តិចបំផុត, ពន្យារកំរពុង queue ច្រើនបំផុត, អត្រាបាត់ packet កំពុលបំផុត, ចំនួន retransmit packet, ប្រេកទទួល និង queue បញ្ជូន។

`path_stat_into(&mut Vec<PathStat>)` បំពេញ snapshot តាមផ្លូវ កាំមាន `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`។ `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` ផ្តល់ស្វែងរកមួយមុខ។

### ទម្រង់ខ្សែ និង FEC

Module `wire` រក្សា 11-byte packet header, frame ដែលអាច compose បាន, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` និង `PacketKind` ជាដើម អាច construct ឬ inspect packet ដោយដកចេញពី session។

Module `fec` រក្សា `FecEncoder`, `FecDecoder` និង `FecParityFrame` ផ្តល់ FEC (Forward Error Correction) ក្រុម ក្រៅ session; `fec_group_len` និង `fec_parity_cnt` របស់ `MpConfig` គ្រប់គ្រង ratio លំនាំដើមក្នុង session។

### ការកំណត់

| កាំ                                | តម្លៃលំនាំដើម  | អត្ថន័យ                               |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | MTU ដើម និងដែនខាងលើ                   |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | window session                        |
| `path_max`                         | 32             | ដែនផ្លូវ                              |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | ពន្យារ និង ACK បន្ថយ frequency        |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | keepalive និង idle timeout            |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC group និងចំនួន parity packet      |
| `cc`                               | លំនាំដើម       | ការកំណត់ការគ្រប់គ្រង congestion ផ្លូវ |

## លម្អិតការវាស់វែងអានភាព

${ ./bench/detail.md }
