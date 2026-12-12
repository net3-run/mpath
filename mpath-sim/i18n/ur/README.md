# تعینیت پسند نیٹ ورک اور NAT سیمیولیٹر

`mpath-sim` ملٹی پاتھ پروٹوکولز کو خالص میموری میں چلاتا ہے: ورچوئل گھڑی ڈسکریٹ ایونٹس کو آگے بڑھاتی ہے، 9 حالتوں والا NAT گیٹوے میپنگ اور فلٹرنگ طے کرتا ہے، لنکس کنفیگریشن کے مطابق تاخیر، پیکیٹ ڈراپ اور رفتار کی حد عائد کرتے ہیں؛ اسی کوڈ سے منٹوں کے طویل WAN منظرنامے چند ملی سیکنڈ میں دوبارہ قابلِ تکرار نتائج کے ساتھ مکمل ہو جاتے ہیں۔

یہ حقیقی نیٹ ورک انٹرفیس سے وابستہ نہیں ہوتا اور نہ ہی اسے ایسنکرونس رن ٹائم کی ضرورت ہوتی ہے؛ `SimWorld` کے ذریعے نوڈز، سوکٹس، لنکس اور پانچنگ ہوسٹس ظاہر کرتا ہے تاکہ یونٹ ٹیسٹس اور ریگریشن کیسز انہیں براہِ راست چلا سکیں۔

## استعمال اور انٹرفیس

```rust
//! تعینیت پسند ورچوئل نیٹ ورک میں ہینڈ شیک مکمل کرنے اور ایک فلو منتقل کرنے کا مظاہرہ۔

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // مستقل سیڈ پیکیٹ ڈراپ، جِٹر اور ٹائمنگ کو مکمل طور پر دوبارہ قابلِ تکرار بناتا ہے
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

  // ورچوئل سوکٹ بائنڈ کریں اور سرور کا پبلک ایڈریس حاصل کریں
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // ہر بار ورچوئل وقت کو 2 ms آگے بڑھائیں، دونوں فریقوں کے ہینڈ شیک مکمل ہونے تک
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

  // ایک فلو بھیجیں اور دوسرے سرے پر اسے پڑھیں، آخر میں FIN کے ساتھ اختتام کریں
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
  println!("ورچوئل وقت {:?} پر {} بائٹس موصول ہوئے", world.elapsed(), got.len());
  Ok(())
}
```

مکمل کوڈ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs) میں موجود ہے۔

### `SimWorld`

`SimWorld::new(seed)` ایک کلون کیے جا سکنے والا ورلڈ ہینڈل بناتا ہے؛ ایک ہی سیڈ اور آپریشنز کے سلسلے سے یکساں نتائج حاصل ہوتے ہیں۔

- `add_node` / `add_node_with_nat`: نوڈ اور NAT طرزِ عمل شامل کرتے ہیں، نوڈ ID واپس کرتے ہیں۔
- `bind_socket` / `bind_socket_with_mtu`: نوڈ پر ورچوئل UDP یا TCP سوکٹ بائنڈ کرتے ہیں۔
- `node_pub_addr`: NAT میپنگ کے بعد نوڈ کا پبلک ایڈریس حاصل کرتا ہے۔
- `set_node_profile` / `set_socket_profile`: لنک پیرامیٹرز تبدیل کرتے ہیں۔
- `set_blackout` / `set_socket_blackout`: لنک انٹراپٹ کی مشمولہ کرتے ہیں۔
- `rebind_nat`: نوڈ کا پبلک IP تبدیل کرتا ہے، جو رومنگ منظرناموں کے لیے موزوں ہے۔
- `node_stat`: مجموعی ارسال و دریافت، پیکیٹ ڈراپ اور ECN شمار پڑھتا ہے۔
- `now` / `elapsed` / `advance_by` / `step`: ورچوئل وقت آگے بڑھاتے ہیں۔
- `enable_pcap` / `take_pcap`، `enable_trace` / `take_trace`: پیکیٹ کیپچر اور ہر پیکیٹ کے ہیڈر کا ٹریس حاصل کرتے ہیں۔

### `LinkProfile`

ایک طرفہ لنک کی طبعی اور آپریٹر خصوصیات بیان کرتا ہے؛ ڈیفالٹ قدر 20 ms کا صاف لنک ہے:

- `prop_delay`، `jitter`: پراپیگیشن تاخیر اور یکساں جِٹر۔
- `bw_bps`، `queue_byte_cap`: DropTail بنچ مارک بینڈوڈتھ اور قسط کی زیادہ سے زیادہ گنجائش۔
- `policer_bps`، `policer_burst_byte`، `policer_peak_bps`، `policer_peak_burst_byte`، `policer_ecn`: واحد یا دو رفتار ٹوکن بکٹ، جو پیکیٹس ڈراپ یا ECN مارک کر سکتا ہے۔
- `loss_ppm`، `ge_enter_ppm`، `ge_stay_ppm`: آزاد پیکیٹ ڈراپ اور Gilbert-Elliott بَرستی پیکیٹ ڈراپ۔
- `reorder_ppm`، `reorder_delay`، `heavy_tail_ppm`، `heavy_tail_delay`: غیر ترتیب اور ہیوی ٹیل تاخیر کے اچانک اضافے۔
- `ack_compress_span`: چھوٹے ACKs کو یکجا کرتا ہے۔
- `blackout`، `block_udp`، `mtu`: لنک انٹراپٹ، صرف UDP بلاک، اور پاتھ MTU بلیک ہول۔
- `codel_target`، `codel_interval`، `codel_ecn`: CoDel فعال قسط انتظام۔
- `tcp_rto`: قابلِ اعتماد TCP کے ڈیٹا سیکشنز ڈراپ ہونے کے بعد دوبارہ ارسال کرنے کا انتظار۔

`SimLinkStat` ہر سمت میں ارسال و دریافت شدہ بائٹس اور پیکیٹس کی تعداد، نیز بے ترتیب، قسط، ٹوکن بکٹ، NAT، MTU، CoDel اور بلیک ہول جیسے ڈراپ اسباب، ECN مارکس اور TCP ریٹرانسمیشنز کے شمار کو یکجا کرتا ہے۔

### `SimNat`

`SimNat`، `NatType` کے مطابق روتنگ کرنے والا حقیقی اسٹیٹ گیٹوے ہے: کنیکل NAT کے لیے اینڈ پوائنٹ سے آزاد میپنگ برقرار رکھتا ہے، سیمیٹرک NAT کے لیے مقصد کے ٹوپل کے مطابق پورٹ مختص کرتا ہے، اور بالترتیب اینڈ پوائنٹ سے آزاد، ایڈریس پر مبنی اور پورٹ پر مبنی انکمنگ فلٹرنگ نافذ کرتا ہے۔ `with_port_range` میپنگ پورٹ اسپیس کو محدود یا وسیع کر سکتا ہے تاکہ سخت سیمیٹرک منظرنامے تیار کیے جا سکیں۔

### سیشن چلانا

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: سیشنز کے ایک جوڑے کی ارسال و دریافت اور ٹائمرز کو آگے بڑھاتا ہے۔
- `drive_flow_li(world, flow_li, step)`: متعدد `SimFlow` گروپس کو ایک ہی بنچ مارک نوڈ شیئر کرتے ہوئے بیک وقت آگے بڑھاتا ہے۔
- `run_pair(world, future_a, future_b, max_sim_dur)`: ورچوئل وقت پر دو futures کو متوازی طور پر پول کرتا ہے، جو پانچنگ جیسے ایسنکرونس عملوں کے لیے موزوں ہے۔

### پانچنگ اور ریلیے

`world.host(node_id)` ایک `SimPunchHost` واپس کرتا ہے، جو `mpath_punch::PunchHost` کو نافذ کرتا ہے اور حقیقی پانچنگ حکمتِ عملیوں کو سیمیولیٹڈ نوڈز پر چلانے دیتا ہے۔ `SimControlPair::new(world, ep_a, ep_b, one_way)` پراپیگیشن تاخیر والے کنٹرول چینلز کا ایک جوڑا بناتا ہے، جو `ControlChannel` اور `PunchSignal` دونوں کو نافذ کرتا ہے۔

`RelayLink::new(inner, relay_addr, peer_addr, channel)` کسی بھی لنک پر 4 بائٹس کا `ChannelData` ہیڈر شامل کرتا ہے اور چینل کے مطابق ریلیے ٹریفک کو ملٹی پلیکس کرتا ہے؛ `RelayQueue::push_drop_oldest` اور `PushOutcome` محدود قسط اور ڈراپ حکمتِ عملی فراہم کرتے ہیں، جبکہ `ChannelDataHdr` ہیڈر کی انکوڈنگ اور ڈیکوڈنگ سنبھالتا ہے۔

### پیکیٹ کیپچر اور ٹریس

`PcapWriter` libpcap فارمیٹ میں فائل لکھ سکتا ہے، جس سے Wireshark کے ذریعے جانچ آسان ہو جاتی ہے؛ `SimPacketTrace` ہر بھیجے گئے پیکیٹ کے نوڈ، پیکیٹ کی قسم، سیکوئنس نمبر اور طول کو ریکارڈ کرتا ہے تاکہ اوور ہیڈ اور FEC تناسب کی تصدیق کی جا سکے۔

### متعلقہ کریٹس

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：زیرِ معائنے sans-I/O سیشن۔
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：لنک اور بفر کے انتزاعی طبقات۔
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT کی قسم کی تعریفیں۔
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：نقلی میزبان پر پنچ ہولنگ حکمتِ عملی چلانا۔
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：اسی سیشن کا حقیقی رن ٹائم پر نفاذ۔
