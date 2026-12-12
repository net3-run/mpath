# پروتکل انتقال قابل‌اعتماد چندمسیره

`MpSession` ماشینِ حالتِ انتقالِ قابل‌اعتمادِ چندمسیره بدون I/O است: فراخوان، داده‌بازهای دریافت‌شده و `Instant` را به آن می‌سپارد و داده‌بازهای آمادهٔ ارسال را از آن خارج می‌کند. دست‌زدن، فضای شمارهٔ بستهٔ مستقلِ هر مسیر، بازفراخوانی انتخابی میان‌مسیری، زمان‌بندی جریان و کنترل احتقان، همگی درونِ ماشینِ حالت انجام می‌شوند.

در یک نشست، می‌توان برای هر جریان یکی از کانال‌های ارسال `Control` / `Highspeed` / `Smooth` را انتخاب کرد؛ هر مسیر دو کانال کنترل ازدحام پرسرعت و روان را در نظر نگه می‌دارد. مسیرها قابل افزودن، بازنشستگی، تصاحب درجا و اتصال مجدد هستند؛ کاربرد در چند کارت شبکه، گشت‌وگذار و سوییچ شکست.

هسته وابستگی به حلقهٔ زمان‌بندیِ ناهمزمان ندارد. قالب سیم از [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) استفاده می‌شود، الگوریتم ازدحام از [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) و رانندهٔ ناهمزمان را در [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) و [hio](https://atomgit.com/net3/hio) ببینید.

## عملکرد

${ ./bench/overview.md }

## استفاده و رابط

```rust
//! نمایش ایجاد دو طرفهٔ `MpSession` بدون حلقهٔ زمان‌بندی روی صف حلقهٔ درونیِ حافظه و تبادل داده.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // داده‌بازهای آمادهٔ ارسالِ این دور را بردارید و بسته‌بسته به طرف مقابل بسپارید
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

  // سرور پورت محلی را پیش‌تعیین می‌کند، کلاینت مسیر سرور را فعالانهٔ اضافه می‌کند
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // دست‌یابی رفت‌وبرگشتی تا هر دو طرف به حالت Active برسند
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // باز کردن یک جریان مرتب پرسرعت، نوشتن و پایان دادن
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // تحریک بازسازیِ طرف مقابل و استخراج بلوک کامل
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

`new(role, cfg, local_port_li, now)` نشست می‌سازد؛ `state`، `role`، `conv`، `is_active`، `is_closed`، `peer_caps` و `peer_mtu` حالت اتصال را می‌پرسند.

ورودی داده `on_datagram(path_id, &[u8], now)` و بدون-کپی `on_datagram_bytes(path_id, Bytes, now)` است که مقدار بازگشتی تعداد بایت مصرف‌شده است. خروجی داده `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` است، یا با `poll_transmit_into` روی `TxSink` مستقیم در استخر بافر فراخوان نوشته می‌شود. `next_timer(now)` لحظهٔ بعدیِ لازم برای تحریک را برمی‌گرداند.

رابط جریان: `open_stream(class, ordered)` جریان می‌سازد، `queue_send` / `queue_send_or_return` می‌نویسد، `finish_stream` ارسال را پایان می‌دهد، `poll_chunk` یک `Chunk { stream, data, fin }` استخراج می‌کند و `set_stream_class` می‌تواند کانالِ جریان فعال را درجا تغییر دهد.

داده‌گرم‌های غیرقابل‌اعتماد سطح نشست با `max_datagram_payload`، `queue_datagram` و `poll_datagram` مدیریت می‌شوند.

### مدیریت مسیر

`add_path` / `add_path_with_caps` / `add_path_with_meta` مسیر اضافه می‌کند و شمارهٔ مسیر را برمی‌گرداند. `add_path_with_meta` بر اساس خانوادهٔ آدرس، MTU اولیه و سقف کاوش را انتخاب می‌کند: IPv4 از 1340 بایت آغاز و سقف 1472، IPv6 از 1200 بایت آغاز و سقف 1452، و حدسِ چارچوبِ بزرگ تا 8972. با `MAY_FRAGMENT` کاوش به بالا رد می‌شود؛ اگر پاره‌سازی پشتیبانی نشود، `on_path_emsgsize` سقف را بدون RTT تنگ می‌کند، سپس با گام محلی و توقف زودهنگام به بالا کاوش می‌کند. اگر بسته‌های کوچک نرمال باشند ولی بسته‌های بزرگ به‌توالی گم شوند، به چالهٔ سیاه تفسیر شده، به 1200 برمی‌گردد و با عقب‌نشینی ۳، ۸، ۱۵، ۳۰ ثانیه‌ای دوباره کاوش می‌کند.

- `add_path_at` با لینکِ جدید، اسلات بازنشسته را درجا تصاحب می‌کند و وضعیت شمارهٔ بستهٔ خط را حفظ می‌سازد.
- `retire_path` / `retire_stale_path` مسیرِ مشخص‌شده یا بی‌پاسخِ طولانی‌مدت را بازنشسته می‌کند و `free_path_slot_cnt` اسلات‌های قابل بازیابی را می‌پرسد.
- `rebind_path` پس از تغییر آدرس، طرف مقابل را دوباره متصل می‌کند و `find_rebind_path` مسیرهای قابل اتصال مجدد را یافت می‌کند.
- `on_path_lost` مسیر را از دست‌رفته علامت می‌زند و `drain_path` پس از تخلیهٔ بسته‌های در جریان، مسیر را می‌بندد.
- `register_peer_addr` / `is_known_peer` آدرس‌های قابل‌قبولِ طرف مقابل را نگه می‌دارند و `observed_addr` / `announce_observed_addr` با آدرس مشاهده‌شدهٔ NAT سروکار دارند.

### جریان، ازدحام و داده‌گرم

`StreamClass` شامل `Control` (سیگنالینگ و کاتالوگ)، `Highspeed` (تودهٔ پیش‌زمینه) و `Smooth` (پشت‌زمینه و کم‌تأخیر) است؛ ترتیب زمان‌بندی `Control > Highspeed > Smooth`، `Smooth` حدحداقلِ ضدگرسنگی را رزرو می‌کند. `set_congestion_mode(mode, now)` حالت `mpath-cc` را برای تمام مسیرهای غیرقابل‌اعتماد تغییر می‌دهد.

`PathState` شامل `Probe`، `Active`، `Standby`، `Draining` و `Closed` است و `is_live` مشخص می‌کند آیا هنوز می‌تواند ترافیک را ببارد. `CloseReason` بستن عادی، مهلت‌گذرانی، مشغول، خطای پروتکل، رد، عدم انطباق نسخه و عدم انطباق نشست را تمایز می‌دهد.

### پایش

`stats()` یک `SessionStats` برمی‌گرداند، شامل حالت، شمارهٔ نشست، تعداد مسیر، تعداد مسیر فعال، پنجره و بایت‌های در جریان، نرخ تحویل و نرخ pacing، کمینهٔ `srtt`، بیشینهٔ تأخیر صف، بدترین نرخ گم‌شدگی بسته، تعداد بسته‌های ارسالی مجدد، بافر دریافت و صف ارسال.

`path_stat_into(&mut Vec<PathStat>)` لحظه‌شماریِ تک‌تک مسیرها را پر می‌کند؛ فیلدها شامل `link_idx`، `slot`، `state`، `reliable`، `ipv6`، `remote`، `srtt_us`، `loss_ppm`، `cwnd`، `inflight`، `delivered`، `rx_byte` و `mtu` هستند. `path_bind`، `path_mtu`، `path_srtt`، `path_delivered` و `path_rx_byte` پرسش تک‌مقدار فراهم می‌کنند.

### قالب سیم و FEC

ماژول `wire` سربرگ ۱۱ بایتی، فریم‌های ترکیب‌پذیر، `AckFrame` / `SackRange`، `Hello` / `HelloAck`، `CloseReason` و `PacketKind` را صادرات می‌کند و امکان ساخت یا بازرسی بسته خارج از نشست را می‌دهد.

ماژول `fec`، `FecEncoder`، `FecDecoder` و `FecParityFrame` را صادرات می‌کند و تصحیح خطای پیشروِ توده‌ای را خارج از نشست فراهم می‌آورد؛ `fec_group_len` و `fec_parity_cnt` در `MpConfig` نسبت پیش‌فرض داخل نشست را کنترل می‌کنند.

### پیکربندی

| فیلد                               | مقدار پیش‌فرض  | معنی                             |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | MTU اولیه و سقف                  |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | پنجرهٔ نشست                      |
| `path_max`                         | 32             | سقف مسیر                         |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | تأخیر و کاهش فرکانس تأیید        |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | حفظ زنده و مهلت بی‌کاری          |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | طول توده و تعداد بستهٔ کنترل FEC |
| `cc`                               | پیش‌فرض        | پیکربندی کنترل ازدحام مسیر       |

## جزئیات ارزیابی عملکرد

${ ./bench/detail.md }
