# كۆپ يوللۇق ئىشەنچلىك يوللاش پروتوكولى

`MpSession` I/O سىزمىغان كۆپ يوللۇق ئىشەنچلىك يوللاش ھالەت ماشىنىسى: چاقىرىغۇچى ئېلىنغان دېگراممىلار ۋە `Instant` نى كىرىتىدۇ، ھازىرلانماقچە دېگراممىلارنى چىقىرىدۇ. قول مەللىش، ھەر يولغا ئايرىم پاكېت نومۇرى بوشلۇقى، يوللار ئارىسىدىن تاللاپ قايتا يوللاش، ئاقار پروگراممىلاش ۋە كىرگىن باشقۇرۇش ھەممىسى ھالەت ماشىنىسى ئىچىدە تاماملىنىدۇ.

بىر سەسسىيە ئىچىدە ئاقار بويىچە `Control` / `Highspeed` / `Smooth` يوللاش قانىلىنى تاللىغىلى بولىدۇ، ھەر بىر يولدا يۇقىرى سۈرئەتلىك ۋە سىلىق بولغان ئىككى كىرگىن باشقۇرۇش قانىلى ساقلانىدۇ؛ يوللارنى قوشۇش، بوشىتىش، ئورنىدا ئالماشتۇرۇش ۋە قايتا باغلاش مۇمكىن، بۇ كۆپ تور كارتىسى، رومىڭ ۋە كەڭەشمە ئالماشتۇرۇش ئۈچۈن ئىشلىتىلىدۇ.

ئاساسىي قىسىم ئاسىنخرون ئىجرا مۇھىتىغا تايىنمايدۇ. سىزىق فورماتى [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) نى قايتا ئىشلىتىدۇ، كىرگىن ئالگورىزىمى [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) نى قايتا ئىشلىتىدۇ، ئاسىنخرون ھەرىكلەندۈرۈش [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ۋە [hio](https://atomgit.com/net3/hio) دە كۆرۈلىدۇ.

## ئىقتىدار

${ ./bench/overview.md }

## ئىشلىتىش ۋە ئارائۇز

```rust
//! ھۆججەت مەلۇمات كەينىگە قايتىش تۈزىتىشىدە ئىجرا ۋاقتى يوق ئىككى `MpSession` قارشى تەرەپنى قۇرۇپ، مەلۇمات ئالمىشىشنى كۆرسىتىدۇ.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // بۇ باشتا ھازىرلانماقچە دېگراممىلارنى چىقىرىپ، پاكېت-پاكېت قارشى تەرەپكە تاپشۇرىدۇ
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

  // سېرۋېر تەرەپ يەرلىك پورتنى ئالدىن تەڭشەيدۇ، كلىيېنت تەرەپ سېرۋېر يولنى ئۆزى قوشىدۇ
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // قارشى-قايتىم قول مەللىشنى ئالماشتۇرۇش، ھەر ئىككى تەرەپ Active ھالەتكە كىرگۈچە
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // يۇقىرى سۈرئەتلىك تەرتىپلىك ئاقارنى ئېچىپ، يېزىپ ۋە تاماملايدۇ
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // قارشى تەرەپنى قايتا تۈزۈلۈشكە ھەرىكلەندۈرۈپ، تولۇق بۆلەكلەرنى چىقىرىدۇ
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

`new(role, cfg, local_port_li, now)` سەسسىيەنى قۇرىدۇ؛ `state`، `role`، `conv`، `is_active`، `is_closed`، `peer_caps`، `peer_mtu` ئارقىلىق ئالاقە ھالىتىنى سورايدۇ.

دېگرامما كىرىش نۇقتىسى `on_datagram(path_id, &[u8], now)` ۋە نۆل كۆچۈرۈش `on_datagram_bytes(path_id, Bytes, now)`، قايتۇرۇلۇدىغان قىممەت سەرپ قىلىنغان بىتلار سانى. دېگرامما چىقىش نۇقتىسى `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`، ياكى `TxSink` نىڭ `poll_transmit_into` ئارقىلىق چاقىرىغۇچى بۇففېر ئامبىرىغا ئورنىدا يېزىدۇ. `next_timer(now)` كېيىنكى ھەرىكلەندۈرۈشكە تەلەپ قىلىنىدىغان ۋاقىتنى قايتۇرىدۇ.

ئاقار ئارائۇزى: `open_stream(class, ordered)` ئاقارنى قۇرىدۇ، `queue_send` / `queue_send_or_return` يېزىدۇ، `finish_stream` يوللاشنى تاماملايدۇ، `poll_chunk` بۆلەكنى `Chunk { stream, data, fin }` شەكلىدە چىقىرىدۇ، `set_stream_class` ئاكتىپ ئاقارنى ئورنىدا بوشقا قانىلغا ئالماشتۇرىدۇ.

سەسسىيە دەرىجىدىكى ئىشەنچسىز دېگراممىلار `max_datagram_payload`، `queue_datagram` ۋە `poll_datagram` بىلەن بېجىرىلىدۇ.

### يول باشقۇرۇش

`add_path` / `add_path_with_caps` / `add_path_with_meta` يول قوشۇپ يول نومۇرىنى قايتۇرىدۇ. `add_path_with_meta` ئادرېس گۇرۇپپىسى بويىچە باشلانغۇچ MTU ۋە تەكشۈرۈش چەكلىمىسىنى تاللايدۇ: IPv4 1340 بىتلدىن باشلىنىپ، چەكلىمىسى 1472، IPv6 1200 بىتلدىن باشلىنىپ، چەكلىمىسى 1452، كاتتىن رەسمى 8972 گىچە بولالايدۇ. `MAY_FRAGMENT` بولسا يۇقىرىغا تەكشۈرۈشنى ئۆتكۈزۈۋېتىدۇ؛ بۆلەكنى قوللىمىغاندا `on_path_emsgsize` نۆل RTT بىلەن يۇقىرى چەكنى تارقاتىدۇ، كېيىن پلاتو ۋە ئەھلىر توختىتۇش پەللىكى بىلەن يۇقىرىغا تەكشۈرىدۇ. كىچىك پاكېتلار نورمال بولسا چوڭ پاكېتلار ئۈزلۈكسىز يوقىلىپ قالسا قارا تۈنىك دەپ قارايدۇ، 1200 گە تۆۋەنلىتىپ كېيىن 3، 8، 15، 30 سېكۇنت ئاستا-ئاستا يېنىپ قايتا تەكشۈرىدۇ.

- `add_path_at` يېڭى زىنجىر بىلەن بوشىتىلغان ئورۇننى ئورنىدا ئالماشتۇرىدۇ، يول پاكېت نومۇرى ھالىتىنى ساقلايدۇ.
- `retire_path` / `retire_stale_path` بەلگىلەنگەن ياكى ئۇزۇن ۋاقىت جاۋابسىز يوللارنى بوشىتىدۇ، `free_path_slot_cnt` بوشىتىلىدىغان ئورۇنلارنى سورايدۇ.
- `rebind_path` ئادرېس ئۆزگەرگەندىن كېيىن قارشى تەرەپنى قايتا باغلايدۇ، `find_rebind_path` قايتا باغلىغىلى بولىدىغان يوللارنى تاپىدۇ.
- `on_path_lost` يول يوقىلىشنى بەلگىلەيدۇ، `drain_path` يولدىكى پاكېتلار تامام بولغاندىن كېيىن تاقايدۇ.
- `register_peer_addr` / `is_known_peer` قوبۇل قىلىنىدىغان قارشى تەرەپ ئادرېسلىرىنى باشقۇرىدۇ، `observed_addr` / `announce_observed_addr` NAT كۆرۈلگەن ئادرېسلىرىنى بېجىرىدۇ.

### ئاقار، كىرگىن ۋە دېگرامما

`StreamClass` دىن `Control` (سىگنال ۋە مۇندەرىجە)، `Highspeed` (ئالدى تەرەپتەكى تومبا) ۋە `Smooth` (كەينى تەرەپ ۋە تۆۋەن كېچىكىش) دەپ ئۈچكە بۆلىنىدۇ؛ پروگراممىلاش تەرتىپى `Control > Highspeed > Smooth`، `Smooth` ئاچىلىشسىزلىقتىن ساقلىنىش چىگرىمىنى ساقلايدۇ. `set_congestion_mode(mode, now)` ھەممە ئىشەنچسىز يوللاردا `mpath-cc` ھالىتىنى ئالماشتۇرىدۇ.

`PathState` دىن `Probe`، `Active`، `Standby`، `Draining`، `Closed`، `is_live` يەنىلا ئاقار كۆتۈرەلەمدۇ يوق دېمەن. `CloseReason` نورمال تاقاش، ۋاقىت ئۆتۈش، ماڭىدارلىق، پروتوكول خاتالىقى، رەت قىلىش، ۋەرسىيە ماسلىشىشسىزلىق ۋە سەسسىيە ماسلىشىشسىزلىق قاتارلىقلارنى پەرقلايدۇ.

### كۆزىتىش

`stats()` `SessionStats` قايتۇرىدۇ، ئىچىدە ھالەت، سەسسىيە نومۇرى، يول سانى، ئاكتىپ يول سانى، كۆز ۋە يولدىكى بىتلار، تەقسىملىنىش سۈرئىتى ۋە pacing سۈرئىتى، ئەڭ كىچىك `srtt`، ئەڭ چوڭ قۇرۇلۇش كېچىكىشى، ئەڭ ياخشىسىز يوقىلىش نىسبىتى، قايتا يوللانغان پاكېت سانى، قوبۇل بۇففېرى ۋە يوللاش تۈزىتىشى بار.

`path_stat_into(&mut Vec<PathStat>)` ھەر بىر يول بويىچە تېكشۈرۈش تېپىشلىرىنى تولدۇرىدۇ، مەلۇمات ۋەزىپىلىرىگە `link_idx`، `slot`، `state`، `reliable`، `ipv6`، `remote`، `srtt_us`، `loss_ppm`، `cwnd`، `inflight`، `delivered`، `rx_byte`، `mtu` كىرىدۇ. `path_bind`، `path_mtu`، `path_srtt`، `path_delivered`، `path_rx_byte` بىردىنبىر سوراق ئۇرۇن بېرىدۇ.

### سىزىق فورماتى ۋە FEC

`wire` مودۇلى 11 بىتللىق كۆڭلۈك تىتىشى، بىرلەشتۈرۈلگەن رامكا، `AckFrame` / `SackRange`، `Hello` / `HelloAck`، `CloseReason` ۋە `PacketKind` قاتارلىق تىپلارنى چىقىرىدۇ، سەسسىيەسىز پاكېت قۇرۇش ياكى تەكشۈرۈش مۇمكىن.

`fec` مودۇلى `FecEncoder`، `FecDecoder` ۋە `FecParityFrame` نى چىقىرىدۇ، سەسسىيەدىن سىرتتا بۆلەك ئالدىن قاتتىقلىق ئېلىپ كېلىدۇ؛ `MpConfig` نىڭ `fec_group_len` ۋە `fec_parity_cnt` سەسسىيە ئىچىدىكى سۈپەتتە كۆرسەتەش نىسبىتىنى كونترول قىلىدۇ.

### سېتەلگە

| مەلۇمات ۋەزىپىسى                   | سۈپەتتە قىممەت | مەنىسى                              |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | باشلانغۇچ ۋە چەكلىك MTU             |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | سەسسىيە كۆزى                        |
| `path_max`                         | 32             | يول چەكلىمىسى                       |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | كېچىككەن ۋە تۆۋەنلىتىلگەن تەسلىكلەش |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | ساقلاش ۋە بوش ۋاقىت توختىتىش        |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC گۇرۇپپا ۋە تەكشۈرۈش پاكېت سانى  |
| `cc`                               | سۈپەتتە        | يول كىرگىن باشقۇرۇش سېتەلگىسى       |

## ئىقتىدار باھا تەپسىلاتى

${ ./bench/detail.md }
