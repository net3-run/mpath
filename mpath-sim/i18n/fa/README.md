# شبکهٔ قطعی و شبیه‌ساز NAT

`mpath-sim` پروتکل‌های چندمسیری را در حافظهٔ خالص اجرا می‌کند: ساعت مجازی رویدادهای گسسته را پیش می‌برد، دروازهٔ NAT با ۹ حالت، نگاشت و فیلتر را تعیین می‌کند، پیوندها بر اساس پیکربندی تأخیر، از دست رفتن بسته و محدودیت سرعت اعمال می‌کنند؛ همین کد می‌تواند سناریوهای WAN چنددقیقه‌ای را در عرض میلی‌ثانیه اجرا کند و نتایج تکرارپذیر تولید کند.

این ابزار به کارت شبکهٔ واقعی وابسته نیست و به زمان‌بندی ناهمگام متکی نیست؛ از طریق `SimWorld`، گره‌ها، سوکت، پیوندها و میزبان سوراخ‌زنی را در دسترس قرار می‌دهد تا تست‌های واحد و موارد بازگشتی بتوانند مستقیماً آن‌ها را هدایت کنند.

## استفاده و رابط‌ها

```rust
//! نمونه‌ای از انجام دست‌دادن و انتقال یک جریان در شبکهٔ مجازی قطعی.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // بذر ثابت، از دست رفتن بسته، نوسان و زمان‌بندی را کاملاً تکرارپذیر می‌کند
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

  // سوکت مجازی را ببندید و آدرس عمومی سرور را دریافت کنید
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // هر بار ۲ ms زمان مجازی را پیش ببرید تا دست‌دادن هر دو طرف کامل شود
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

  // یک جریان ارسال کنید و در طرف مقابل آن را بخوانید، سپس با FIN پایان دهید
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
  println!("در زمان مجازی {:?}، {} بایت دریافت شد", world.elapsed(), got.len());
  Ok(())
}
```

کد کامل را در [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs) ببینید.

### `SimWorld`

`SimWorld::new(seed)` یک دستگیرهٔ قابل کلون از جهان ایجاد می‌کند؛ بذر و ترتیب عملیات یکسان، نتایج یکسانی تولید می‌کنند.

- `add_node` / `add_node_with_nat` : گره و رفتار NAT را اضافه می‌کند و شناسهٔ گره را برمی‌گرداند.
- `bind_socket` / `bind_socket_with_mtu` : یک سوکت مجازی UDP یا TCP را روی گره می‌بندد.
- `node_pub_addr` : آدرس عمومی گره پس از نگاشت NAT را دریافت می‌کند.
- `set_node_profile` / `set_socket_profile` : پارامترهای پیوند را جایگزین می‌کند.
- `set_blackout` / `set_socket_blackout` : قطع پیوند را شبیه‌سازی می‌کند.
- `rebind_nat` : باعث می‌شود گره آدرس عمومی خود را تغییر دهد و سناریوهای رومینگ را پوشش دهد.
- `node_stat` : شمارش‌های انباشتهٔ ارسال و دریافت، از دست رفتن بسته و ECN را می‌خواند.
- `now` / `elapsed` / `advance_by` / `step` : زمان مجازی را پیش می‌برند.
- `enable_pcap` / `take_pcap`، `enable_trace` / `take_trace` : ضبط بسته و ردپای سرآیند هر بسته.

### `LinkProfile`

ویژگی‌های فیزیکی و اپراتوری یک پیوند یک‌سویه را توصیف می‌کند؛ مقادیر پیش‌فرض یک پیوند پاک با تأخیر ۲۰ ms هستند:

- `prop_delay`، `jitter` : تأخیر انتشار و نوسان یکنواخت.
- `bw_bps`، `queue_byte_cap` : پهنای باند گلوگاه DropTail و حداکثر ظرفیت صف.
- `policer_bps`، `policer_burst_byte`، `policer_peak_bps`، `policer_peak_burst_byte`، `policer_ecn` : سطل جتونی تک‌نرخ یا دو-نرخ که می‌تواند بسته دور بیندازد یا ECN بزند.
- `loss_ppm`، `ge_enter_ppm`، `ge_stay_ppm` : از دست رفتن مستقل بسته و از دست رفتن دسته‌ای Gilbert-Elliott.
- `reorder_ppm`، `reorder_delay`، `heavy_tail_ppm`، `heavy_tail_delay` : بی‌نظمی و قله‌های تأخیر دنباله‌سنگین.
- `ack_compress_span` : ACKهای کوچک را ادغام می‌کند.
- `blackout`، `block_udp`، `mtu` : قطع پیوند، مسدود کردن فقط UDP و سیاه‌چالهٔ MTU مسیر.
- `codel_target`، `codel_interval`، `codel_ecn` : مدیریت فعال صف CoDel.
- `tcp_rto` : مدت انتظار برای بازفرستادن پس از از دست رفتن بخشی از دادهٔ قابل‌اعتماد TCP.

`SimLinkStat` شمارش ارسال و دریافت بایت/بسته در هر جهت، همچنین دلایل از دست رفتن بسته مانند تصادفی، صف، سطل جتونی، NAT، MTU، CoDel و سیاه‌چاله، به‌همراه نشانه‌گذاری ECN و شمارش بازفرستاده‌های TCP را جمع‌بندی می‌کند.

### `SimNat`

`SimNat` دروازه‌ای واقعی با حالت است که بر اساس `NatType` مسیریابی می‌کند: برای NAT مخروطی، نگاشت‌های مستقل از نقطهٔ انتهایی را نگه می‌دارد، برای NAT متقارن بر اساس توالی مقصد پورت اختصاص می‌دهد، و فیلترهای ورودی مستقل از نقطهٔ انتهایی، وابسته به آدرس و وابسته به پورت را به‌ترتیب پیاده‌سازی می‌کند. `with_port_range` فضای پورتهای نگاشت را محدود یا گسترش می‌دهد تا سناریوهای سخت‌متقارن ایجاد شوند.

### هدایت نشست

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)` : ارسال و دریافت و تایمرهای یک جفت نشست را پیش می‌برد.
- `drive_flow_li(world, flow_li, step)` : چندین `SimFlow` را هم‌زمان پیش می‌برد؛ آن‌ها یک گرهٔ گلوگاه مشترک دارند.
- `run_pair(world, future_a, future_b, max_sim_dur)` : دو future را به‌صورت هم‌زمان در زمان مجازی نمونه‌برداری می‌کند و برای فرایندهای ناهمگام مانند سوراخ‌زنی مناسب است.

### سوراخ‌زنی و رله

`world.host(node_id)` یک `SimPunchHost` برمی‌گرداند که `mpath_punch::PunchHost` را پیاده‌سازی می‌کند و اجازه می‌دهد راهبردهای واقعی سوراخ‌زنی روی گره‌های شبیه‌سازی‌شده اجرا شوند. `SimControlPair::new(world, ep_a, ep_b, one_way)` یک جفت کانال کنترلی با تأخیر انتشار ایجاد می‌کند که هم `ControlChannel` و هم `PunchSignal` را پیاده‌سازی می‌کند.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` روی هر پیوندی سرآیند ۴ بایتی `ChannelData` اضافه می‌کند و ترافیک رله را بر اساس کانال چندراهه می‌کند؛ `RelayQueue::push_drop_oldest` و `PushOutcome` صفی با ظرفیت محدود و سیاست دور انداختن فراهم می‌کنند، `ChannelDataHdr` مسئول رمزگذاری و رمزگشایی سرآیند است.

### ضبط بسته و ردپا

`PcapWriter` می‌تواند خروجی را در قالب libpcap بنویسد تا با Wireshark بررسی شود؛ `SimPacketTrace` گره، نوع بسته، شمارهٔ ترتیب و طول هر پیام ارسالی را ثبت می‌کند تا هزینه‌های اضافی و نسبت FEC تأیید شوند.

### کرات‌های مرتبط

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): نشست sans-I/O مورد آزمایش.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): انتزاع لینک و بافر.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): تعریف‌های نوع NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): اجرای سیاست سوراخ‌زنی روی میزبان شبیه‌سازی‌شده.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): پیاده‌سازی همان نشست روی زمان‌اجرای واقعی.
