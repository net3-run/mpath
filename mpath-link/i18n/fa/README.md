# لینک دیتاگرام بدون زمان‌اجرا

مدل لینک را برای لایه انتقال تعریف کنید که از پیاده‌سازی سوکت جدا باشد: `LinkAddr` / `LinkMeta` آدرس، MTU و قابلیت‌ها را توصیف می‌کنند و `AsyncLink` / `OwnedBuf` ارسال و دریافت ناهمگامِ مبتنی بر بازگرداندن مالکیت را توصیف می‌کنند.

موتور چندمسیری بر اساس `LinkAddr` لینک را انتخاب می‌کند و بر اساس `LinkCaps` تصمیم درباره پردازش دسته‌ای، GSO، ECN و کشف MTU می‌گیرد؛ نیازی نیست بداند لایه زیرین UDP، TCP، رله یا حلقه‌بازگشت حافظه است.

فرمت خطی توسط [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) پیاده‌سازی شده است؛ درایور ناهمگام را می‌توان به [hio](https://atomgit.com/net3/hio) متصل کرد.

## استفاده و رابط‌ها

```rust
//! نمونه‌ای از ساخت و رمزگذاری و رمزگشایی رفت‌وبرگشت `LinkAddr` و `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // پس از رمزگذاری و رمزگشایی از همان بافر، آدرس باید کاملاً بازیابی شود.
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // هنگام اتصال لینک، اطلاعات متای ثابت را یک‌بار وارد کنید.
  let meta = LinkMeta {
    id: LinkId(1),
    kind: LinkKind::UdpV4,
    caps: LinkCaps::BATCH_SEND | LinkCaps::BATCH_RECV,
    mtu: 1472,
    gso_max_seg: 1,
    local: addr,
  };
  assert!(meta.kind.is_udp());
  Ok(())
}
```

### `LinkAddr` و `LinkMeta`

`LinkAddr` با یک طرح یکپارچه انواع آدرس‌های لینک را نمایش می‌دهد: `kind`، `port_hint`، 16 بایت `ip` (IPv4 به‌صورت `::ffff:a.b.c.d` ذخیره می‌شود) و `scope_id`؛ کدگذاری با طول ثابت آن `ADDR_WIRE_LEN` بایت است.

`unspec(kind)` یک آدرس جایگزین ایجاد می‌کند؛ `loopback_v4(port)` آدرس لینک حلقه‌بازگشت IPv4 به‌شکل `127.0.0.1` می‌سازد که برای آزمایش و معیارهای حلقه‌بازگشت کاربرد دارد؛ `from_socket_addr` / `from_tcp_addr` از `SocketAddr` ساخته می‌شوند؛ `to_socket_addr` فقط برای آدرس‌های UDP/TCP نتیجه برمی‌گرداند؛ `is_v4_mapped` پیشوند نگاشت IPv4 را تشخیص می‌دهد.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` تشخیص می‌دهند که آیا آدرس در سراسر جهان مسیریابی‌پذیر است یا خیر؛ زیرشبکه‌های خصوصی، CGNAT، Fake-IP، حلقه‌بازگشت، لینک‌محلی و آدرس‌های مستند را کنار می‌گذارند؛ `mpath-pubip` و `mpath-doh` از همین مجموعه بررسی استفاده می‌کنند.

`LinkMeta` توصیفی است که پس از اتصال دیگر تغییر نمی‌کند: شناسه لینک `id`، نوع `kind`، قابلیت‌ها `caps`، حداکثر اندازه بسته `mtu`، حداکثر تعداد بخش‌های GSO `gso_max_seg` و آدرس محلی `local`.

### رمزگذاری و رمزگشایی اختیاری IP

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` با استفاده از یک بایت نشانگر خانواده (`0` / `4` / `6`) و 4/16 بایت آدرس، نقاط انتهایی IPv4/IPv6 را به‌صورت اختیاری کدگذاری می‌کنند؛ این قابلیت برای استفاده مجدد در پیام‌های سطح کنترل `bbb` و `msync` است.

### `LinkKind` و `LinkCaps`

`LinkKind` موارد `UdpV4` / `UdpV6` / `UdpDual`، `TcpV4` / `TcpV6` / `TcpDual`، `Relay`، `Overlay`، `InMemory` و `Custom` را پوشش می‌دهد؛ `is_udp` / `is_tcp` / `is_socket` برای انشعاب‌بندی استفاده می‌شوند.

`LinkCaps` یک مقدار `u16` از بیت‌های قابلیت است:

- `BATCH_SEND` / `BATCH_RECV`: ارسال و دریافت دسته‌ای.
- `GSO` / `GRO`: بارگذاری‌نشده‌سازی بخش‌بندی در ارسال و تجمیع در دریافت.
- `ECN`: قابلیت خواندن و نوشتن نشانگر ECN.
- `IPV6`: لینک IPv6.
- `LOCAL_ONLY`: فقط در دستگاه محلی در دسترس است.
- `RELIABLE_STREAM`: حامل جریان قابل‌اعتماد و مرتب‌شده؛ بازفرستادن سطح بسته و کنترل ازدحام را نادیده می‌گیرد.
- `MULTIPLEX_RELAY`: قالب فریم چندتاییِ رله.
- `MAY_FRAGMENT`: عدم تکه‌نشینی تضمین نمی‌شود؛ کشف MTU به سمت بالا نادیده گرفته می‌شود.

### `RxMeta`

اطلاعات متای تکمیل دریافت: `len` تعداد بایت‌های معتبر، `src` آدرس طرف مقابل، `gso_seg` تعداد بخش‌های تجمیع‌شده، `ecn` بیت ECN، `head` جابه‌جایی شروع متن ساده و `buf_idx` شاخص اسلات بافر. `plain` مقدار پیش‌فرض بدون اطلاعات بارگذاری‌نشده‌سازی را می‌سازد.

### `AsyncLink` و `OwnedBuf`

`OwnedBuf` انتزاع مالکیت برای بافرهای تخصیص‌یافته از مجموعه است: `as_slice` / `as_mut_slice`، `clear`، `copy_from`، `try_copy_from` (در صورت کمبود ظرفیت `false` برمی‌گرداند)، `truncate`، `capacity` و همچنین `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend` اختیاری. `Vec<u8>` این ویژگی را پیاده‌سازی کرده است.

`AsyncLink<B: OwnedBuf>` به زمان‌اجرا وابسته نیست و future برگشتی قید `Send` ندارد:

- `meta`: مرجع `&LinkMeta` را برمی‌گرداند.
- `send_to(dst, buf)` / `recv_from(buf)`: پس از ارسال یا دریافت، بافر را بازگردانده و `(نتیجه، buf)` را برمی‌گرداند.
- `recv_meta_from(buf)`: همراه با `RxMeta` دریافت می‌کند؛ `recv_meta_bytes` مستقیماً داده را در `BytesMut` دریافت می‌کند و برای بک‌اند‌های غیرپشتیبان‌شده `Unsupported` برمی‌گرداند.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: مسیرهای سریعِ غیرمسدودکننده؛ `None` نشان‌دهنده `WouldBlock` یا عدم پشتیبانی است.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: رزرو فضای سر، بسته‌بندی درجا و ارسال بافرهای آماده.
