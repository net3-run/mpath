# تۆڕی دیاریکراو و شبیه‌سازى NAT

`mpath-sim` ڕێگە بە پرۆتۆکۆلە فرەڕێڕەوییەکان دەدات لە تەنها بیرگەدا کار بکەن: کاتژمێری مەجازی ڕووداوە گسستەکان پێش دەخات، دەرگای NATی 9-دۆخی نەخشەکردن و پاڵاوتن دیاری دەکات، پەیوەندییەکان بەپێی ڕێکخستن دواخستن، لەدەستدانی پاکێت و سنووردارکردنی خێرایی جێبەجێ دەکەن، و هەمان کۆد دەتوانێت لە چەند میلی‌چرکەیەکدا سیناریۆی WANی چەند خولەکێک تەواو بکات و ئەنجامەکان دووبارە بەرهەم بهێنێتەوە.

بە کارتێکی تۆڕی ڕاستەقینەوە پەیوەست نابێت و پشت بە ڕێکخستنی ناهەمان‌کاتیش ناگرێت؛ لە ڕێگەی `SimWorld`ەوە گرێ، socket، پەیوەندی و میزبانی دروستکردنی ڕێڕەوی تونێل ئاشکرا دەکات، بۆ ئەوەی تاقیکردنەوەی یەکەیی و حاڵەتەکانی تاقیکردنەوەی گەڕانەوە ڕاستەوخۆ کۆنترۆڵیان بکەن.

## بەکارهێنان و ڕووکارەکان

```rust
//! نموونەیەک بۆ تەواوکردنی دەست‌لێدان و گواستنەوەی ڕەوتێک لە تۆڕێکی مەجازیی دیاریکراودا.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // داناوەی جێگیر لەدەستدانی پاکێت، هەژان و ڕیزبەندیی کات بە تەواوی دووبارەبەرهەمهێنەوە دەکات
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

  // socketی مەجازی بەستە و ناونیشانی گشتیی لای خزمەتگوزار وەربگرە
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // هەر جار 2 ms کاتی مەجازی پێش بخە، تا هەردو لایەن دەست‌لێدانەکە تەواو بکەن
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

  // ڕەوتێک بنێرە و لە لای دیکە بخوێنەوە، لە کۆتاییدا بە FIN کۆتایی پێ بهێنە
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
  println!("لە کاتی مەجازی {:?}، {} بایت وەرگیرا", world.elapsed(), got.len());
  Ok(())
}
```

کۆدی تەواو لە [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs) ببینە.

### `SimWorld`

`SimWorld::new(seed)` دەستەیەکی جیهان دروست دەکات کە دەتوانرێت کلۆن بکرێت؛ هەمان داناوە و زنجیرەی کردارەکان هەمان ئەنجام بەرهەم دەهێنن.

- `add_node` / `add_node_with_nat`: گرێ و ڕەفتاری NAT زیاد دەکات و IDی گرێ دەگەڕێنێتەوە.
- `bind_socket` / `bind_socket_with_mtu`: socketی مەجازیی UDP یان TCP لەسەر گرێیەک دەبەستێت.
- `node_pub_addr`: ناونیشانی گشتیی گرێکە دوای نەخشەکردنی NAT وەردەگرێت.
- `set_node_profile` / `set_socket_profile`: پارامەتەرەکانی پەیوەندی دەگۆڕێت.
- `set_blackout` / `set_socket_blackout`: پچڕانی پەیوەندی شبیه‌سازی دەکات.
- `rebind_nat`: وا لە گرێکە دەکات IPی گشتیی خۆی بگۆڕێت، بۆ داهێنانی سیناریۆی گەڕان.
- `node_stat`: ژماردنی کۆکراوەی گواستنەوە و وەرگرتن، لەدەستدانی پاکێت و ECN دەخوێنێتەوە.
- `now` / `elapsed` / `advance_by` / `step`: کاتی مەجازی پێش دەخەن.
- `enable_pcap` / `take_pcap`، `enable_trace` / `take_trace`: پاکێت‌گرتن و شوێنکەوتنی سەری پاکێتەکان.

### `LinkProfile`

تایبەتمەندییە فیزیکی و ئۆپەراتۆرییەکانی پەیوەندییەکی یەک‌لایەنە وەسف دەکات؛ بەهای بنەڕەتی پەیوەندییەکی پاک و 20 msە:

- `prop_delay`، `jitter`: دواخستنی بڵاوکردنەوە و هەژانی یەکسان.
- `bw_bps`، `queue_byte_cap`: پانی باندی قەیرانی DropTail و سنووری سەرەوەی ڕیز.
- `policer_bps`، `policer_burst_byte`، `policer_peak_bps`، `policer_peak_burst_byte`، `policer_ecn`: سەبەتەی توکنی یەک‌خێرایی یان دوو‌خێرایی، کە دەتوانێت پاکێت لەدەست بدات یان ECN بنووسێت.
- `loss_ppm`، `ge_enter_ppm`، `ge_stay_ppm`: لەدەستدانی سەربەخۆ و لەدەستدانی پاکێتی کۆمەڵەیی Gilbert-Elliott.
- `reorder_ppm`، `reorder_delay`، `heavy_tail_ppm`، `heavy_tail_delay`: ڕیزبەندیی هەڵئاوساو و لوتکەکانی دواخستنی heavy-tail.
- `ack_compress_span`: تێکەڵکردنی ACKـە بچووکەکان.
- `blackout`، `block_udp`، `mtu`: پچڕانی پەیوەندی، تەنها بلۆککردنی UDP و ڕووباری ڕەشی MTUی ڕێڕەو.
- `codel_target`، `codel_interval`، `codel_ecn`: بەڕێوەبردنی چالاکانی ڕیز بە CoDel.
- `tcp_rto`: چاوەڕوانیی دووبارەناردنەوە دوای لەدەستچوونی پارچەیەکی هەڵگرتووی TCPی متمانەپێکراو.

`SimLinkStat` ژماردنی بایت و پاکێتی گواستنەوە و وەرگرتنی هەر ئاراستەیەک کۆدەکاتەوە، لەگەڵ هۆکارەکانی لەدەستدانی پاکێت وەک هەڕەمەکی، ڕیز، سەبەتەی توکن، NAT، MTU، CoDel و ڕووباری ڕەش، لەگەڵ نیشانەکانی ECN و ژمارەی دووبارەناردنەوەکانی TCP.

### `SimNat`

`SimNat` دەرگایەکی ڕاستەقینەی دۆخە کە بەپێی `NatType` ڕێڕەو دەکات: بۆ NATی کۆنی نەخشەکانی سەربەخۆ لە کۆتایی هەڵدەگرێت، بۆ NATی هاوسەنگ پۆرت بەپێی تۆماری ئامانج دابەش دەکات، و بەپێی جۆرەکە پاڵاوتنی هاتنی سەربەخۆ لە کۆتایی، پەیوەست بە ناونیشان یان پەیوەست بە پۆرت جێبەجێ دەکات. `with_port_range` دەتوانێت بوارەکانی پۆرتی نەخشەکردن تەسک یان فراوان بکات، بۆ دروستکردنی سیناریۆی هاوسەنگی توند.

### کۆنترۆڵکردنی کۆبوونەوە

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: گواستنەوە و وەرگرتن و کاتژمێرەکانی جووتێک کۆبوونەوە پێش دەخات.
- `drive_flow_li(world, flow_li, step)`: چەندین `SimFlow` بە هاوکات پێش دەخات، کە هەموویان هەمان گرێی قەیران هاوبەش دەکەن.
- `run_pair(world, future_a, future_b, max_sim_dur)`: دوو futureـەکە بە شێوەی هاوکات لەسەر کاتی مەجازی دەپشکنێت؛ بۆ پرۆسە ناهەمان‌کاتەکانی وەک دروستکردنی ڕێڕەوی تونێل گونجاوە.

### دروستکردنی ڕێڕەوی تونێل و ڕێکخستن

`world.host(node_id)` `SimPunchHost` دەگەڕێنێتەوە کە `mpath_punch::PunchHost` جێبەجێ دەکات، بۆ ئەوەی ستراتیژییە ڕاستەقینەکانی دروستکردنی ڕێڕەوی تونێل لەسەر گرێی شبیه‌سازی کار بکەن. `SimControlPair::new(world, ep_a, ep_b, one_way)` جووتێک کەناڵی کۆنترۆڵ بە دواخستنی بڵاوکردنەوە دروست دەکات و هەردوو `ControlChannel` و `PunchSignal` جێبەجێ دەکات.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` سەری 4 بایتی `ChannelData` بە هەر پەیوەندییەک دەزەدێت و ترافیکی ڕێکخستن بەپێی کەناڵ دووبارە بەکار دەهێنێت؛ `RelayQueue::push_drop_oldest` و `PushOutcome` ڕیزێکی سنووردار و ستراتیژیی لەدەستدانی دابین دەکەن، `ChannelDataHdr`یش کۆدکردن و کۆدکردنەوەی سەرەکان بەڕێوە دەبات.

### پاکێت‌گرتن و شوێنکەوتن

`PcapWriter` دەتوانێت دەرچوون بە شێوەی libpcap بنووسێت، بۆ ئەوەی بە Wireshark پشکنین بکرێت؛ `SimPacketTrace` گرێ، جۆری پاکێت، ژمارەی ڕیزبەندی و درێژیی هەر پاکێتێکی نێردراو تۆمار دەکات، بۆ پشتڕاستکردنەوەی خەرجی و ڕێژەی FEC.

### crateـە پەیوەندیدارەکان

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：دانیشتنی sans-I/Oی ژێر تاقیکردنەوە.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：ئەبستراکشنی پەیوەندی و کاش.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：پێناسەکانی جۆری NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：جێبەجێکردنی ستراتیژیی تونلکردن لەسەر میوانداریی شبیه‌سازی‌کراو.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：جێبەجێکردنی هەمان دانیشتن لەسەر ڕانتامی ڕاستەقینە.
