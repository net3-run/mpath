# බහු-පථ ආරක්ෂිත ප්‍රවාහන ප්‍රොටෝකෝලය

`MpSession` යනු I/O රහිත බහු-පථ ආරක්ෂිත ප්‍රවාහන අවස්ථා යන්ත්‍රයකි: ඡේදකයා ලැබුණු දත්තපත්‍ර සහ `Instant` එයට යැවීමෙන්, යැවීමට අවශ්‍ය දත්තපත්‍ර අපනයනය කරයි. හසුම් කිරීම, පථ-දාර නිදහස් පැකට් අනුපිළිවෙල ඉඩකඩ, පථ-ඔබි තෝරාගත් නැවත-යැවීම, ස්‍ථරා නියැදීම සහ ඉදිරිපත්-පාලනය ආදිය සියල්ල අවස්ථා යන්ත්‍රය තුළම සම්පූර්ණ වේ.

එකම සැසියකට ස්‍ථරා අනුව `Control` / `Highspeed` / `Smooth` යැවීම් සැඩය තෝරා ගත හැක; පථ එකකට ඉහළ-වේග සහ සුමට යැවීම් ඉදිරිපත්-පාලන සැඩ දෙකක් පවත්වා ගනී; පථ එකතු කිරීම, විරාජනය, තැන-පිහිටුවන සම්ප්‍රාප්තිය සහ නැවත-බැඳීම කළ හැක, බහු-නෙට්වාක්-පුද්දල, රෝමිං සහ දෝෂ-පෙරළීම සඳහා.

මූලික පර්‍යාය async runtime මත රඳා නොනවී. රේඛා ආකෘතිය [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) නැවත භාවිතා කරයි, ඉදිරිපත්-අල්ගොරිතම [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) නැවත භාවිතා කරයි, async drive සඳහා [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) සහ [hio](https://atomgit.com/net3/hio) බලන්න.

## දාරා

${ ./bench/overview.md }

## භාවිතය සහ අයිනටෆේස්

```rust
//! මතකයේ loopback cue එකක් උෙළ runtime-රහිත `MpSession` ප්‍රතිවාඛීන් දෙදෙනාක් සකසා, දත්ත හුවමාරු කරන පරීක්ෂාමාත්‍රික නිරූපණය.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // මෙම වරදේ යැවීමට අවශ්‍ය දත්තපත්‍ර අපනයනය කර, පැකට්-පැකට් අනෙක් පැතියට ලබා දෙයි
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

  // සේවාදායකයා නිවැරදි පෝර්ටුව පෙර-නියමිත කරයි, ග්‍රාහකයා ස්වයං-ක්‍රීයව සේවාදායකයා පථය එකතු කරයි
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // යාත්‍රා-ප්‍රතිපාතය හසුම් කිරීම, ප්‍රතිවාඛීන් දෙදෙනාම Active වෙනතුරු
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // ඉහළ-වේග විනිශ්චය ස්‍ථරාව විවෘත කර, ලියා නිම කරයි
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // අනෙක් පැතිය නැවත-ගොනු කිරීම සංචාලනය කර, සම්පූර්ණ chunk එක අපනයනය කරයි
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

`new(role, cfg, local_port_li, now)` සැසියක් සෑදේ; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` සම්බන්ධතා අවස්ථාව විමසයි.

දත්ත ප්‍රවේශය `on_datagram(path_id, &[u8], now)` සහ ශුන්ය-පිටපත් `on_datagram_bytes(path_id, Bytes, now)` මගින්, ප්‍රතිලාභ අගය වායු වන බයිට ගණනයි. දත්ත නික්මුම `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` හෝ `TxSink` හි `poll_transmit_into` මගින් ඡේදකයා බෆර් තෛලයට තැන-පිහිටුවන ලිපි කරයි. `next_timer(now)` සංචාලනය අවශ්‍ය ඊළඟ භාගය ප්‍රතිලාභ කරයි.

ස්‍ථරා අයිනටෆේස්: `open_stream(class, ordered)` ස්‍ථරාවක් සෑදේ, `queue_send` / `queue_send_or_return` ලිපි කරයි, `finish_stream` යැවීම නිම කරයි, `poll_chunk` `Chunk { stream, data, fin }` අපනයනය කරයි, `set_stream_class` සක්‍රීය ස්‍ථරාවකට තැන-පිහිටුවන සැඩය මාරු කළ හැක.

සැසිය-පෙළ අවිශ්වාසනීය දත්තපත්‍ර `max_datagram_payload`, `queue_datagram` සහ `poll_datagram` මගින් සැකසේ.

### පථ පරිපාලනය

`add_path` / `add_path_with_caps` / `add_path_with_meta` පථ එකතු කර පථ අංකය ප්‍රතිලාභ කරයි. `add_path_with_meta` ලිපිපත්‍ර පවුල අනුව මුල් MTU සහ අනාවරණය ඉහළ සීමාව තෝරා ගනී: IPv4 1340 බයිටින් ආරම්භ කර, ඉහළ සීමාව 1472, IPv6 1200 බයිටින් ආරම්භ කර, ඉහළ සීමාව 1452, jumbo frame උපදේශ 8972 දක්වා. `MAY_FRAGMENT` ඇති විට ඉහළ අනාවරණය අමතක කරයි; ඡේදන-රහිත සහය ඉහළ අනාවරණයේදී `on_path_emsgsize` මගින් ශුන්ය RTT සිඟවීමෙන් ඉහළ සීමාව සිඟවනු ලැබේ, ඉතරින් terrace සහ මූලික-නවත්වීම පියවර ඉහළට අනාවරණය කරයි. කුඩා පැකට් සාමාන්‍ය වන අතර විශාල පැකට් අනුපිළිවෙල නැතිවන විට කළු කුහරයක් ලෙස තීරණය කර, 1200 දක්වා පහත් කර 3, 8, 15, 30 තත්පර backoff නැවත අනාවරණය කරයි.

- `add_path_at` නව සම්බන්ධතාවයෙන් විරාජිත ස්ලොට් තැන-පිහිටුවන සම්ප්‍රාප්තිය ලබා ගනී, රේඛා පැකට් අනුපිළිවෙල අවස්ථාව රැකේ.
- `retire_path` / `retire_stale_path` නියමිත හෝ දිගු-කාලීන ප්‍රතිචාර-රහිත පථ විරාජනය කරයි, `free_path_slot_cnt` ආපසු ලබා ගත හැකි ස්ලොට් සංඛ්‍යාව විමසයි.
- `rebind_path` ලිපිපත්‍ර වෙනස් වීමෙන් පසු අනෙක් පැති නැවත බැඳේ, `find_rebind_path` නැවත-බැඳීමට හැකි පථ සොයා ගනී.
- `on_path_lost` පථය නැතිවූ බව ලකුණු කරයි, `drain_path` මාර්ග-පැකට් හිස් කිරීමෙන් පසු වැසේ.
- `register_peer_addr` / `is_known_peer` පිළිගත හැකි අනෙක්-පැති ලිපිපත්‍ර පවත්වා ගනී, `observed_addr` / `announce_observed_addr` NAT නිරීක්ෂණ ලිපිපත්‍ර සැකසයි.

### ස්‍ථරා, ඉදිරිපත්වීම සහ දත්තපත්‍ර

`StreamClass` `Control` (සංඥා සහ ලැයිස්තුව), `Highspeed` (මුල්-තැන batch) සහ `Smooth` (පසු-තැන සහ අඩු-දැනීම්) ලෙස බෙදේ; නියැදීම් පිළිවෙල `Control > Highspeed > Smooth`, `Smooth` starvation-prevention අවමය ආරක්ෂා කරයි. `set_congestion_mode(mode, now)` සියලු අවිශ්වාසනීය පථ සඳහා `mpath-cc` රටාව මාරු කරයි.

`PathState` `Probe`, `Active`, `Standby`, `Draining`, `Closed` ලෙස, `is_live` තවදුරටත් දරා වාහනය හැකි බව තීරණය කරයි. `CloseReason` සාමාන්‍ය වැසීම, කාල-අතිවා, busy, ප්‍රොටෝකෝල දෝෂ, ප්‍රතික්ෂේප, අනුවාද අභේදනය සහ සැසිය අභේදනය ආදිය වෙන් කරයි.

### නිරීක්ෂණය

`stats()` `SessionStats` ප්‍රතිලාභ කරයි, අවස්ථාව, සැසිය අංකය, පථ සංඛ්‍යාව, සක්‍රීය පථ සංඛ්‍යාව, කවුළුව සහ මාර්ග-බයිට, බෙදා හැරීම වේගය සහ pacing වේගය, අඩුම `srtt`, ඉහළම රොස්ටා දැනීම, නරකම පැකට්-දැමුම් අනුපාතය, නැවත-යැවුම් පැකට් සංඛ්‍යාව, ලැබීම් බෆරය සහ යැවීම් කූ ආදිය අඩංගුයි.

`path_stat_into(&mut Vec<PathStat>)` පථ-පිළිවෙල ඡායාරූප පිරවයි, ක්ෂේත්‍ර `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu` ආදිය අඩංගුයි. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` තනි විමසීම් ලබා දේ.

### රේඛා ආකෘතිය සහ FEC

`wire` මොඩියූලය බයිට 11 ශීර්ෂකය, සංයෝජන-යෝජන-ෆ්‍රේම්, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` සහ `PacketKind` ආදිය export කරයි, සැසියෙන් තනි-කර දත්ත-පැකට් නිර්මාණය හෝ පරීක්ෂා කළ හැක.

`fec` මොඩියූලය `FecEncoder`, `FecDecoder` සහ `FecParityFrame` export කරයි, සැසියෙන් පිට කූ-ප්‍රතිශීලි FEC ලබා දේ; `MpConfig` හි `fec_group_len` සහ `fec_parity_cnt` සැසිය තුළ මූලික අනුපාතය පාලනය කරයි.

### වින්‍යාසය

| ක්ෂේත්‍ර                           | මූලික අගය      | අර්ථය                                |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | මුල් සහ ඉහළ MTU                      |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | සැසිය කවුළුව                         |
| `path_max`                         | 32             | පථ ඉහළ සීමාව                         |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | ප්‍රමාද සහ අඩු-විචාර ACK             |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | පවත්වා-ගැනීම සහ නිෂ්ක්‍රීය කාල-අතිවා |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC කූ සහ පරීක්ෂා-පැකට් සංඛ්‍යාව     |
| `cc`                               | මූලික          | පථ ඉදිරිපත්-පාලන වින්‍යාසය           |

## දාරා මිනුම් විස්තර

${ ./bench/detail.md }
