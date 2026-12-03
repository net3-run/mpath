# ملٹی پاثل قابلِ اعتماد ٹرانسفر پروٹوکول

`MpSession` ایک I/O سے آزاد ملٹی پاثل قابلِ اعتماد ٹرانسفر اسٹیٹ مشین ہے: کالر ملنے والے ڈیٹاگرام اور `Instant` داخل کرتا ہے، اور بھیجنے کے لیے ڈیٹاگرام نکالتا ہے۔ ہینڈشیک، ہر پاثل کا آزاد پیکٹ نمبر اسپیس، کراس پاثل سلیکٹو ریٹرانسمشن، اسٹریم شیڈولنگ اور کانگسٹن کنٹرول سب اسٹیٹ مشین کے اندر مکمل ہوتے ہیں۔

ایک ہی سیشن اسٹریم کے مطابق `Control` / `Highspeed` / `Smooth` سینڈنگ چینل منتخب کر سکتا ہے، ہر پاثل ہائی اسپڈ اور سموتھ دو کانگسٹن کنٹرول چینلز برقرار رکھتا ہے؛ پاثل شامل کئے جا سکتے ہیں، ریٹائر کئے جا سکتے ہیں، ان پلیس ٹیک اوور اور ری بائنڈ ہو سکتے ہیں، جو ملٹی NIC، روئینگ اور فیلور اوور کے لیے استعمال ہوتے ہیں۔

کور کسی ایسنک رن ٹائم پر منحصر نہیں۔ وائر فارمیٹ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) کی بحالی سے استعمال ہوتا ہے، کانگسٹن الگورتھم [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) سے، ایسنک ڈرائیونگ دیکھیں [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) اور [hio](https://atomgit.com/net3/hio)۔

## کارکردگی

${ ./bench/overview.md }

## استعمال اور انٹرفیس

```rust
//! ڈیمو: میموری لُپ بیک کویو پر دو رن ٹائم فری `MpSession` پیئرز قائم کرنا اور ڈیٹا کی تبادلہ کرنا۔

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // اس راؤنڈ کے بھیجنے کے لیے ڈیٹاگرام نکالیں، ہر پیکٹ کو پیئر کو دیں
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

  // سرور سائیڈ لوکل پورٹ پہلے سے سیٹ کرتا ہے، کلائنٹ سرور پاثل شامل کرتا ہے
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // گراؤنڈ ٹریپ ہینڈشیک، جب تک دونوں Active میں داخل نہ ہو جائیں
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // ہائی اسپڈ آرڈرڈ اسٹریم کھولیں، لکھیں اور اختتام کریں
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // پیئر کو ڈرائیو کریں اور مکمل چنک نکالیں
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

`new(role, cfg, local_port_li, now)` سیشن تیار کرتا ہے؛ `state`، `role`، `conv`، `is_active`، `is_closed`، `peer_caps`، `peer_mtu` کنکشن اسٹیٹ کا سوال کرتے ہیں۔

ڈیٹا انٹری `on_datagram(path_id, &[u8], now)` اور زیرو کاپی `on_datagram_bytes(path_id, Bytes, now)` ہے، ریٹرن ویلیو کنسَم شدہ بائٹس کی تعداد ہے۔ ڈیٹا آئوٹ `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` ہے، یا `TxSink` کے `poll_transmit_into` کا استعمال کرتے ہوئے کالر کے بافر پول میں ان پلیس لکھیں۔ `next_timer(now)` اگلا موڑ واپس کرتا ہے جب ڈرائیو کی ضرورت ہو۔

اسٹریم انٹرفیس: `open_stream(class, ordered)` اسٹریم تیار کرتا ہے، `queue_send` / `queue_send_or_return` لکھتا ہے، `finish_stream` سینڈنگ ختم کرتا ہے، `poll_chunk` `Chunk { stream, data, fin }` نکالتا ہے، `set_stream_class` فعال اسٹریم کے لیے ان پلیس چینل سوئچ کر سکتا ہے۔

سیشن لیول غیر قابلِ اعتماد ڈیٹاگرام `max_datagram_payload`، `queue_datagram` اور `poll_datagram` سے ہندل کیے جاتے ہیں۔

### پاثل مینجمنٹ

`add_path` / `add_path_with_caps` / `add_path_with_meta` پاثل شامل کرتے ہیں اور پاثل نمبر واپس کرتے ہیں۔ `add_path_with_meta` ایڈریس فیملی کے مطابق ابتدائی MTU اور پروب سیلنگ منتخب کرتا ہے: IPv4 1340 بائٹس سے شروع، سیلنگ 1472، IPv6 1200 بائٹس سے شروع، سیلنگ 1452، جنبو فریم ہنٹ 8972 تک جا سکتا ہے۔ `MAY_FRAGMENT` کے ساتھ اپر پروبنگ چھوڑ دی جاتی ہے؛ فیگمینٹیشن سپورٹ ہونے پر `on_path_emsgsize` زیرو RTT سے اپر باؤنڈ تنگ کرتا ہے، پھر پلیٹ فارم اور ایئرلی اسٹاپ اسٹیپ کے مطابق اوپر پروب کرتا ہے۔ چھوٹے پیکٹس نارمل ہو کر بڑے پیکٹس مسلسل لوست ہوں تو بلیک ہول کا تعین کیا جاتا ہے، 1200 پر واپس گرا کر 3، 8، 15، 30 سیکنڈ بیک آف سے دوبارہ پروب کیا جاتا ہے۔

- `add_path_at` نئے لنک سے ریٹائرڈ سلاٹ کو ان پلیس ٹیک اوور کرتا ہے، لائن پیکٹ نمبر اسٹیٹ برقرار رکھتا ہے۔
- `retire_path` / `retire_stale_path` مقررہ یا طویل وقت سے بغیر جواب پاثل کو ریٹائر کرتے ہیں، `free_path_slot_cnt` ری سائل سلاٹس کا سوال کرتا ہے۔
- `rebind_path` ایڈریس تبدیلی کے بعد پیئر کو دوبارہ بائنڈ کرتا ہے، `find_rebind_path` ری بائنڈ ایبل پاثل تلاش کرتا ہے۔
- `on_path_lost` پاثل لوست کو نشان زد کرتا ہے، `drain_path` ان فلاٹ پیکٹس کو ڈرین کرنے کے بعد بند کر دیتا ہے۔
- `register_peer_addr` / `is_known_peer` قابلِ قبول پیئر ایڈریس برقرار رکھتے ہیں، `observed_addr` / `announce_observed_addr` NAT مشاہدہ ایڈریسز ہینڈل کرتے ہیں۔

### اسٹریمس، کانگسٹن اور ڈیٹاگرام

`StreamClass` کو `Control` (سگنلنگ اور ڈائریکٹری)، `Highspeed` (فور گراؤنڈ بچ) اور `Smooth` (بیک گراؤنڈ اور لو لیٹنسکی) میں تقسیم کیا گیا ہے؛ شیڈولنگ آرڈر `Control > Highspeed > Smooth` ہے، `Smooth` اینٹی اسٹر ویشن لاؤر باؤنڈ برقرار رکھتا ہے۔ `set_congestion_mode(mode, now)` تمام غیر قابلِ اعتماد پاثلز کے لیے `mpath-cc` موڈ سوئچ کرتا ہے۔

`PathState` کے طور پر `Probe`، `Active`، `Standby`، `Draining`، `Closed` ہوتے ہیں، `is_live` فیصلہ کرتا ہے کہ ٹریفک ابھی بھی کیری کیا جا سکتا ہے۔ `CloseReason` نارمل کلوز، ٹائم آؤٹ، بزی، پروٹوکول ایرر، رِجیکشن، ویریژن مچ اور سیشن مچ کی تمیز کرتا ہے۔

### نگرانی

`stats()` `SessionStats` واپس کرتا ہے، جس میں اسٹیٹ، سیشن نمبر، پاثل نمبر، ایکٹیو پاثل نمبر، ونڈو اور ان فلاٹ بائٹس، ڈیلیوری ریٹ اور پیسنگ ریٹ، کم از کم `srtt`، زیادہ سے زیادہ کویئنگ ڈیلی، بد ترین لس ریٹ، ریٹرانسمٹڈ پیکٹ نمبر، ریسیو بافر اور سینڈ کویو شامل ہے۔

`path_stat_into(&mut Vec<PathStat>)` فی پاثل سنیپ شاٹ بھرتا ہے، فیلڈز میں `link_idx`، `slot`، `state`، `reliable`، `ipv6`، `remote`، `srtt_us`، `loss_ppm`، `cwnd`، `inflight`، `delivered`، `rx_byte`، `mtu` شامل ہیں۔ `path_bind`، `path_mtu`، `path_srtt`، `path_delivered`، `path_rx_byte` سنگل آئٹم کیری کا امکان دیتے ہیں۔

### وائر فارمیٹ اور FEC

`wire` ماڈیول 11 بائٹ پیکٹ ہیڈر، کمپوسبل فریمز، `AckFrame` / `SackRange`، `Hello` / `HelloAck`، `CloseReason` اور `PacketKind` وغیرہ ٹائپس ایکسپورٹ کرتا ہے، سیشن کے باہر پیکٹس بنانا یا انسپیکٹ کرنا ممکن ہے۔

`fec` ماڈیول `FecEncoder`، `FecDecoder` اور `FecParityFrame` ایکسپورٹ کرتا ہے، سیشن کے باہر بلک فارورڈ ایرر کوریکشن فراہم کرتا ہے؛ `MpConfig` کی `fec_group_len` اور `fec_parity_cnt` سیشن کے اندر ڈیفالٹ ریٹو کنٹرول کرتی ہیں۔

### کانفیگریشن

| فیلڈ                               | ڈیفالٹ ویلیو   | معنی                                  |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | ابتدائی اور زیادہ سے زیادہ MTU        |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | سیشن ونڈو                             |
| `path_max`                         | 32             | پاثل کی حد                            |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | ڈیلی اور فریکوینسی کم کرنے والا اقرار |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | کیپ الائیو اور آئیڈل ٹائم آؤٹ         |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC گروپ اور پیرٹی پیکٹس کی تعداد     |
| `cc`                               | ڈیفالٹ         | پاثل کانگسٹن کنٹرول کانفیگریشن        |

## کارکردگی امتحان کی تفصیلات

${ ./bench/detail.md }
