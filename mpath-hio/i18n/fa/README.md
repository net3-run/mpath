# لایهٔ سازگاری انتقال چندمسیره بر پایهٔ hio

`mpath-hio` جلسهٔ [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) با sans-I/O را به رانت‌تایم [hio](https://atomgit.com/net3/hio) متصل می‌کند.

یک وظیفهٔ reactor وضعیت جلسه را در اختیار دارد، چند وظیفهٔ ارسال/دریافت زنجیره‌های زیربنایی را رانندگی می‌کنند و فراخوان‌های بین‌رشته‌ای از طریق دستگیرهٔ دستهٔ محدودشده با reactor در ارتباطند. این crate فقط سازگاری انجام می‌دهد: استخر صفحهٔ بدون‌کپی، حامل UDP/TCP، چندجاده‌ساز پورت مشترک و میزبان سوراخ‌کاری؛ رانت‌تایم و زمان‌بانی hio را دوباره پیاده‌سازی نمی‌کند.

## مقایسهٔ عملکرد

${ ./bench/overview.md }

## استفاده و رابط

```rust
//! نمایش ایجاد جلسهٔ چندمسیرهٔ UDP با دو زنجیره روی رانت‌تایم hio و انتقال یک جریان.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // سمت سرور دو زنجیرهٔ UDP را روی پورت 0 متصل می‌کند؛ پورت تنها پس از accept واقعاً اشغال می‌شود
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // سمت کلاینت دو زنجیره را روی همان آدرس متصل می‌کند و با آدرس واقعی سرور دو مسیر متقارن می‌سازد
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // یک جریان سری‌مند با سرعت بالا باز می‌شود و پس از ارسال، جهت نوشتن فوراً با FIN بسته می‌شود
    let stream = client
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;
    client
      .handle()
      .send(stream, Bytes::from_static(b"hello mpath-hio"), true)
      .await?;

    let chunk = server
      .handle()
      .recv()
      .await
      .ok_or_else(|| io::Error::other("no chunk"))?;
    println!("{} بایت دریافت شد", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

کد کامل را در [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs) ببینید.

### `SlabPage` و `LocalSlabPool`

`SlabPage` صفحه‌ای قابل‌بازمصرف از arena محلی رشته است و `SLAB_CAP` برابر 2 KiB. این `mpath_link::OwnedBuf` را پیاده‌سازی می‌کند و با نشانگر سر، فضای رزروشده را ثبت می‌کند:

- `clear` / `copy_from` / `try_copy_from`：نوشتن مجدد محتوا در همان بلوک حافظه.
- `reserve_head` / `advance` / `unadvance`：افزودن/حذف سر روی زنجیره به‌صورت درجا، بدون جابه‌جایی بار.
- `prepare_for_rx` / `prepare_len`：آماده‌سازی طول و بازهٔ نوشتنی پیش از دریافت.

`LocalSlabPool::new(prealloc)` آرنا را از پیش تخصیص می‌دهد، `take` صفحه پیش‌فرض را می‌گیرد، `take_for(cap)` کوچک‌ترین صفحه‌ای را می‌گیرد که بتواند `cap` را در خود جای دهد، `SlabPage` با `Drop` بلافاصله به استخر بازگردانده می‌شود، و `trim_idle_rss` در زمان بیکاری صفحات فیزیکی را به سیستم بازمی‌گرداند.

### حامل UDP و TCP

`HioUdpLink` یک سکت UDP بهینه‌شده را پوشش می‌دهد و `AsyncLink<SlabPage>` را پیاده‌سازی می‌کند:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`：سکت تکی یا استخر پورت‌های سریالی.
- `bind_reuse_port`：اشتراک‌گذاری پورت واحد بین workerهای چندریشه‌ای؛ توزیع بر اساس جریان توسط کرنل.
- در زمان ساخت، GSO و `UDP_GRO` لینوکس شناسایی می‌شوند؛ `with_mtu` MTU اعلام‌شدهٔ مسیر را برمی‌زند.
- `set_ttl` TTL در IPv4 یا تعداد پرش در IPv6 را تنظیم می‌کند و `set_ecn` نشانگر ECN خروجی را جابه‌جا می‌کند.

`TcpLink` یک جریان قابل‌اعتماد با چارچوب‌بندی `[u16_be طول | بار]` ارائه می‌دهد، `LinkCaps::RELIABLE_STREAM` را اعلام می‌کند و از طریق هدر ۲ بایتی ذخیره‌شده و بافر تطبیقی صفر-کاپی `BytesMut`، فرستادن و دریافت چارچوب‌بندی‌شده را پشتیبانی می‌نماید (علاوه بر این، `recv_frame_bytes_mut` امکان برش مستقیم چارچوب قابل‌کنترل `BytesMut` را فراهم می‌آورد). `connect` پیوند را برقرار می‌کند، `connect_reuse` و `sim_open_reuse` بازکردن هم‌زمان TCP را پشتیبانی می‌کنند و `TcpListener::bind` و `accept` اتصال‌ها را می‌پذیرند. `TcpError` و `TcpResult` خطاها را گردآوری می‌کنند.

### `HioMpConn` و `HioMpListener`

`HioMpConn` دستگیرهٔ اتصال تک‌جلسه است؛ reactor زیربنایی تا بسته‌شدن ادامه می‌یابد:

- `connect(link_li, peer_addr_li, cfg)`：مکالمهٔ کلاینت؛ مسیرها به‌صورت جفتی بر اساس `(link, peer_addr)` برقرار می‌شوند.
- `listen(link_li, cfg)`：سرور روی زنجیرهٔ متصل‌شده جلسه ایجاد می‌کند.
- `from_punched(role, path_li, cfg)`：استفادهٔ مستقیم از `PunchedPath` به‌دست‌آمده از سوراخ‌کاری، با حفظ تطابق یک‌به‌یک محلی/دور.
- `handle()`：دریافت `&MpShardHandle` worker بین‌ریشه‌ای.
- `local_addr_li()`：آدرس اتصال زنجیرهٔ زیربنایی.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`：افزودن گرم مسیر به جلسهٔ در حال اجرا.
- `path_delivered_li()` / `path_rx_byte_li()`：تجمیع بایت‌های تأییدشده / RX مسیر‌به‌مسیر.
- `telemetry()`：دستگیرهٔ خواندن telemetry بدون مالکیت.
- `into_handle()`：مصرف دستگیره و بردن `MpShardHandle` برای جابه‌جایی بین‌رشته.

`HioMpListener::plan(addr, port_cnt, cfg)` فقط برنامهٔ اتصال را ثبت می‌کند؛ در زمان `accept` پورت درون رانت‌تایم hio متصل می‌شود و `HioMpConn<HioUdpLink>` سمت سرور برمی‌گردد؛ `plan_addr_li` امکان استفادهٔ مجدد آدرس مشخص‌شده را می‌دهد.

### دستگیرهٔ مشترک جلسهٔ `MpSessionHandle`

`HioMpConn` و `MuxSessionHandle` هر دو از طریق `Deref` `MpSessionHandle` را بازمصرف می‌کنند؛ روش‌های جریان، دیتاگرام، دست‌یابی و آمار فقط یک‌بار پیاده‌سازی می‌شوند:

- `open_stream` / `send` / `recv`：جریان مطمئن.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`：دیتاگرام نامطمئن.
- `close`：بستن ظریف.
- `wait_established` / `is_established`：انتظار یا بررسی تکمیل دست‌یابی.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`：آمار و عکس‌بندی مسیر.
- `handle()`：دریافت `MpShardHandle`.

### `MpShardHandle`

دستگیرهٔ محدودشده بین هم‌عامل بین‌ریشه‌ای و reactor، با پشتیبانی از `send` / `recv` / `try_send` / `try_recv`، `open_stream`، `set_stream_class`، `switch_cc`، ارسال/دریافت دیتاگرام و `close`. از بیرون‌رفت وضعیت جلسهٔ `Rc<RefCell<_>>` از رشتهٔ reactor جلوگیری می‌کند.

### `HioMpMux` و `MuxSessionHandle`

`HioMpMux` بر اساس شناسهٔ جلسهٔ محوش‌سازی‌شده، پورت UDP مشترک و یک پورت شنوندهٔ TCP را بازمصرف می‌کند:

- `new(udp_li, tcp_listener_li)`：راه‌اندازی چندجاده‌ساز تک‌رشته.
- `register(key, cfg)`：ثبت جلسه با `ObfsKey` و برگرداندن `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`：اتصال حامل گشتن/رجوع به جلسهٔ موجود.
- `unregister`، `has_session`، `session_cnt`، `udp_addr_li`، `udp_port_li`، `tcp_port_li`：پرسش‌های سطح مدیریت.
- `send_punch`：ارسال بستهٔ کشف سوراخ‌کاری محوش‌سازی‌شده از سکت UDP مشترک.
- `dial_mux_tcp`：مکالمه به پورت شنوندهٔ TCP مشترک طرف مقابل و تکمیل احراز هویت.

`MuxSessionHandle` دستگیرهٔ تک‌جلسهٔ ثبت‌شده در `HioMpMux` است:

- `session_id()`：شمارهٔ جلسهٔ ثبت‌شده.
- `path_cnt()`：تعداد مسیرهای فعلی ثبت‌شده از طریق چندجاده‌ساز.
- بقیهٔ روش‌های جریان، دیتاگرام، دست‌یابی و آمار از طریق `Deref` `MpSessionHandle` را بازمصرف می‌کنند.

`mux_driver_cfg`، `mux_runtime_builder` و `tcp_rx_cap` پیکربندی توصیه‌شدهٔ سرور را ارائه می‌دهند.

### میزبان سوراخ‌کاری

`HioPunchHost` تِریت `PunchHost` از [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) را پیاده‌سازی می‌کند و اتصال UDP، استخر پورت، هم‌زمان‌باز TCP، خواب و ساعت را فراهم می‌آورد تا راهبردهای سوراخ‌کاری مستقیماً روی سکت واقعی اجرا شوند.

`ObfsPunchHost::new(key, dir_client)` یک لایهٔ [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) بر آن می‌پوشاند تا همهٔ راهبردهای سوراخ‌کاری به‌صورت شفاف روی زنجیرهٔ محوش‌سازی‌شده کار کنند؛ `new_aead256` از کلید AES-256-GCM جهت‌دار استفاده می‌کند.

### crateهای مرتبط

- [hio](https://atomgit.com/net3/hio)：رانت‌تایم ناهمگام تکمیلی زیربنایی و سکت.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：ماشین حالت پروتکل چندمسیره.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：انتزاع زنجیره و تِریت بافر.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)：محوش‌سازی و پوشش AEAD.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：راهبردهای سوراخ‌کاری و هماهنگی.

## جزئیات ارزیابی عملکرد

${ ./bench/detail.md }
