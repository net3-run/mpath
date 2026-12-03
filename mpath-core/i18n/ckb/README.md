# ڕێسمای گواستنەوەی متمانەپێکراوی چەند ڕێڕەو

`MpSession` مەشینی دۆخی گواستنەوەی متمانەپێکراوی چەند ڕێڕەو بێ I/Oیە: لای بەکارهێنەر دیتاگرامەکانی وەردەگیران و `Instant` دەخەنە ناویدا، و دیتاگرامەکانی ئەوەندای نێردنەوە دەرهێنان. دەستێوەردان، ژمارەی پاکێتی سەروەری هەر ڕێڕەو، دووبارەنێردنەوەی هەڵبژاردنیکاری ڕێڕەوی دەرەوە، پلانداری ڕۆیشتن و کۆنترۆڵی پڕبوون هەموو لەناو مەشینی دۆخدا تەواو دەکرێن.

هەمان سێشن دەکرێت بەپێی ڕۆیشتن `Control` / `Highspeed` / `Smooth` ناوەڕۆی نێردنەوە هەڵبژێرێت، هەر ڕێڕەو دوو ناوەڕۆی کۆنترۆڵی پڕبوون هەڵدەگرێت: تێڕەوتایی و یەکخەری؛ ڕێڕەوانە دەکرێت زیاد بکرێن، بێکاربکرێن، لە شوێنی خۆدا جێگیر بن و بەرزەوە کونێرن، بۆ چەند NIC، ڕەوانە و گۆڕینی ڕەوانە.

کێر سەرکەوتنی سەرماوەڕۆی ڕەوانە نییە. فۆرماتی ڕەوانە [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) بەکارهێنانەوە دەکات، ئەلگۆریتمی پڕبوون [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) بەکارهێنانەوە دەکات، سەرپەڕی ڕەوانە لە [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) و [hio](https://atomgit.com/net3/hio) بۆ چاودێری بکە.

## کارایی

${ ./bench/overview.md }

## بەکارهێنان و ڕووکار

```rust
//! نموونەی دروستکردنی دوو ڕقەبەری `MpSession` بێ سەرماوەڕۆ لەسەر هێڵی لۆپبێکی بیری، و گۆڕینەوەی داتا.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // دەرهێنانی دیتاگرامەکانی ئەوەندای نێردنەوەی ئەم باڵی، هەر پاکێتێک یەک بە یەک پێشکەشکردن بە ڕقەبەر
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

  // سێرڤەر پێش وێنەی ناوخۆیی دیاری دەکات، کلیێنت چاواکێن ڕێڕەوی سێرڤەری زیاد دەکات
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // دەستێوەردانی ڕەوانە، تا هەردوولا بۆ Active بڕۆن
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // کردنەوەی ڕۆیشتنی تێڕەوتایی ڕیزبەندیی، نووسین و تەواوکردن
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // سەرپەڕی ڕقەبەری ڕێکخستنەوە، و دەرهێنانی ڕیزبەندی تەواو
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

`new(role, cfg, local_port_li, now)` سێشن دروست دەکات؛ `state`، `role`، `conv`، `is_active`، `is_closed`، `peer_caps`، `peer_mtu` پرسیاری دۆخی پەیوەندی دەکەن.

ڤێڵنای داتا `on_datagram(path_id, &[u8], now)` و کۆپیی سifەری `on_datagram_bytes(path_id, Bytes, now)` یە، ڕەوانەی خولای ژمارەی بایتەکانی بەکەرتراودراوە. ڤێڵەدەری داتا `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` یە، یان `poll_transmit_into` ی `TxSink` بۆ نووسینی شوێنی خۆ لە تەوێکی پەڵەیی لای بەکارهێنەردا. `next_timer(now)` دوا دەقی ڕەوانە دەرئەنێت.

ڕووکاری ڕۆیشتن: `open_stream(class, ordered)` ڕۆیشتن دروست دەکات، `queue_send` / `queue_send_or_return` نووسین دەکەن، `finish_stream` نێردنەوە تەواو دەکات، `poll_chunk` `Chunk { stream, data, fin }` دەرهێنان دەکات، `set_stream_class` دەکرێت ناوەڕۆی ڕۆیشتنی چالاک لە شوێنی خۆدا بگۆڕدرێت.

دیتاگرامە ڕاستنەگۆی سێشن بە `max_datagram_payload`، `queue_datagram` و `poll_datagram` دەکرێن.

### بەڕێوەبردنی ڕێڕەو

`add_path` / `add_path_with_caps` / `add_path_with_meta` ڕێڕەو زیاد دەکەن و ژمارەی ڕێڕەو دەگەڕێنەوە. `add_path_with_meta` بەپێی بنەما ئەرکەکان MTU ی سەرەتایی و ڕێژەی ئاماژەیی هەڵدەبژێرێت: IPv4 لە 1340 بایتەوە دەست پێدەکات، ڕێژەی بەرزەوە 1472، IPv6 لە 1200 بایتەوە دەست پێدەکات، ڕێژەی بەرزەوە 1452، ئاماژەی تێکڵاوای گەورە تا 8972. لەگەڵ `MAY_FRAGMENT` ڕەوتکردنی سەرەوە دادەپەڕێنێت؛ کاتێک شاردنەوەی پاکێت پشتگیری ناکرێت، `on_path_emsgsize` بە RTT ی سیفەری ڕێژەی بەرزەوە دادەنێت، و دواتر بە پلانی شوێن و هەنگاوی زوووەستاندن ڕەوتکردنی سەرەوە. کاتێک پاکێتە بچووکەکان ئاسایی ن و پاکێتە گەورەکان بەردەوام دڕان، ڕەوانداری بە تۆرەکی تاریکەوە دیاری دەکرێت، بەرزەوەگەڕانەوە بۆ 1200 و دوایین ڕەوتکردنەوە بە 3، 8، 15، 30 چرکە.

- `add_path_at` ڕووماڵی بێکاربکراو لە شوێنی خۆدا بە زنجیرە نوێ جێگیر دەکات، دۆخی ژمارەی پاکێتەکانی ڕەوانە هەڵدەگرێت.
- `retire_path` / `retire_stale_path` ڕێڕەوی دیاریکراو یان ڕێڕەوی کە درێژەخایەنی وەڵامدەر نییە بێکارب دەکەن، `free_path_slot_cnt` پرسیاری ڕووماڵە گەڕانەوەییەکان دەکات.
- `rebind_path` دوای گۆڕانی ئەرکەکان، ڕقەبەر بەرزەوە کونێر دەکات، `find_rebind_path` ڕێڕەوی کە دەکرێت بەرزەوە کونێربکرێت دەدۆزێتەوە.
- `on_path_lost` ڕێڕەوی دڕاو نیشانە دەکات، `drain_path` دوای بەتاڵکردنەوەی پاکێتە ڕەوانەکانی ناو ڕەوانە، دادەخات.
- `register_peer_addr` / `is_known_peer` ئەرکەکانی ڕقەبەری قبوڵکراوی هەڵدەگرێت، `observed_addr` / `announce_observed_addr` ئەرکەکانی چاوەڕوانی NAT دەکات.

### ڕۆیشتن، پڕبوون و دیتاگرام

`StreamClass` دابەش دەبێت بۆ `Control` (سەلامەتی و پەڕەنامە)، `Highspeed` (گروپی سەرەوە) و `Smooth` (گروپی پشتەوە و کەم ڕەوانە)؛ ڕیزبەندیی پلان `Control > Highspeed > Smooth` یە، `Smooth` ڕێژەی خوارەوەی هەڵگیرانی ڕەوانە بە دروستی. `set_congestion_mode(mode, now)` بۆ هەموو ڕێڕەوانە ڕاستنەگۆکان ڕەوانەی `mpath-cc` گۆڕدەکات.

`PathState` لە `Probe`، `Active`، `Standby`، `Draining`، `Closed` یە، `is_live` دیاری دەکات ئایا هێشتا دەکرێت بارەداتی گواڕێت. `CloseReason` جیاکاریی داخستنەوەی ئاسایی، سەرکەوتنی کات، کاردان، هەڵەی ڕێسما، ڕەتکردنەوە، نەگونجانی ڤێژن و نەگونجانی سێشن و... دەکات.

### چاودێری

`stats()` `SessionStats` دەرئەنێت، پێدەوێت: دۆخ، ژمارەی سێشن، ژمارەی ڕێڕەوان، ژمارەی ڕێڕەوانە چالاکانە، ڕووکار و بایتەکانی ڕەوانە، ڕەوانەی گەیاندن و ڕەوانەی ڕەوانە، کەمترین `srtt`، زۆرترین دواکەوتنی ڕەوانە، خراپترین ڕەوانەی دڕانی پاکێت، ژمارەی پاکێتە دووبارەنێردراوەکان، تەوێکی وەرگرتن و هێڵی نێردنەوە.

`path_stat_into(&mut Vec<PathStat>)` زەماوەری ڕێڕەوی تاکە بە تاکە پڕ دەکات، بەشەکان پێدەوێت: `link_idx`، `slot`، `state`، `reliable`، `ipv6`، `remote`، `srtt_us`، `loss_ppm`، `cwnd`، `inflight`، `delivered`، `rx_byte`، `mtu`. `path_bind`، `path_mtu`، `path_srtt`، `path_delivered`، `path_rx_byte` پرسیاری تاکە ڕەوانە دابین دەکەن.

### فۆرماتی ڕەوانە و FEC

مۆدوولی `wire` بەشی ڕەوانەی 11 بایتی پاکێت، فڕامە تێکەڵاوکراوەکان، `AckFrame` / `SackRange`، `Hello` / `HelloAck`، `CloseReason` و `PacketKind` و... دەرئەنێت، دەکرێت پاکێتە داتاکان بێ سێشن دروست بکرێن یان ڕەوت بکرێن.

مۆدوولی `fec` `FecEncoder`، `FecDecoder` و `FecParityFrame` دەرئەنێت، ڕەوانەی پێشەوەی گروپی بێ سێشن دەبێتەوە؛ `fec_group_len` و `fec_parity_cnt` ی `MpConfig` ڕەوانەی خولای کۆنترۆڵی ڕەوانەی ڕەوانەی ناو سێشن دەکەن.

### ڕێکخستن

| بەش                                | ڕەوانەی خولای  | واتا                                   |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | MTU ی سەرەتایی و بەرزەوە               |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | ڕووکاری سێشن                           |
| `path_max`                         | 32             | ڕێژەی بەرزەوەی ڕێڕەو                   |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | دواکەوتن و کەمکردنەوەی ڕەوانەی وەڵام   |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | ڕاچوون و سەرکەوتنی بەتاڵی              |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | گروپی FEC و ژمارەی پاکێتە چاودێرییەکان |
| `cc`                               | خولای          | ڕێکخستنی کۆنترۆڵی پڕبوونی ڕێڕەو        |

## وردەکاریی سەروەریی کارایی

${ ./bench/detail.md }
