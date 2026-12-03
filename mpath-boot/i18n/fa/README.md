# پرتزنی دوپشته و راه‌اندازی چندمسیره

`mpath-boot` فرایند برقراری ارتباط اپلیکیشن‌های چندمسیره را در یک لایهٔ مستقل راه‌اندازی استخراج می‌کند: بازتاب STUN، پرتزنی هم‌زمان چهارکاناله روی شبکهٔ عمومی و شبکهٔ پوششی/درونی، رقابت UDP، باز شدن هم‌زمان TCP و جابه‌جایی پورت هنگام قطع شبکه، که برای [msync](https://atomgit.com/net3/mpath/tree/main/msync) و [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) مشترک است.

در لایهٔ زیرین از [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)، [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip)، [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) و [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) استفاده می‌شود.

کلاینت طبق RFC 8305 پس‌گام هم‌زمان: ۲۰۰ میلی‌ثانیه پس از شروع پرتزنی UDP، به‌طور هم‌زمان با همهٔ کاندیداهای TCP شماره‌گیری می‌شود؛ نخستین موفق برنده است و اگر UDP مسدود باشد، دیگر کل پنجرهٔ پرتزنی را انتظار نمی‌کشد. پروفایل کاندیدا ابتدا رابط‌های محلی را اسکن می‌کند و در نبود IPv6 عمومی یا ULA، مرحلهٔ STUN نسخهٔ v6 را رد می‌کند.

## استفاده و رابط

```rust
//! نمونه‌سازی ساخت نمای پورت مشترک، پروفایل کاندیدای دوپشته و حامل‌های متن‌ساده/متن‌مخفی.

use std::net::{IpAddr, Ipv4Addr};

use hio::Runtime;
use mpath_boot::{
  BootPortSpec, CLIENT_GLARE_NONCE, ObfsCarrier, PlainCarrier, SharedBootPool, extract_tcp_addr_li,
  extract_udp_addr_li,
};
use mpath_obfs::ObfsKey;

fn main() -> aok::Result<()> {
  let rt = Runtime::new()?;
  rt.block_on(async {
    // خلاصهٔ پورت‌های UDP چهارکاناله مشترک و پورت‌های گوش‌دادن TCP
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // ساخت پروفایل کاندیدای پرتزنی بر اساس IP قابل‌مشاهدهٔ طرف مقابل و استخراج فهرست آدرس‌های UDP/TCP
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // حامل‌های متن‌ساده یا متن‌مخفی بدون‌پیکربندی برای انتخاب در برقراری ارتباط بعدی
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### حامل‌های انتقال

- `PlainCarrier`: انتقال UDP/TCP متن‌ساده با استفاده مستقیم از `HioLink`.
- `ObfsCarrier`: اعمال `ObfsLink` روی هر زیرمسیر UDP/TCP، سازگار با جداسازی پورت مشترک.
- `AeadCarrier`: حامل AES-256-GCM جهت‌دار؛ دو برنامهٔ کلید فقط یک‌بار استخراج شده و توسط `Rc` به همهٔ سوکت‌های پرتزنی به‌اشتراک گذاشته می‌شود.

### استخر پورت‌ها و پروفایل کاندیدا

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: اتصال کانال‌های هم‌زمان v4/v6 شبکهٔ عمومی و شبکهٔ پوششی و تکمیل بازتاب STUN.
- `SharedBootPool`: کش نگاشت STUN، نمای کارت شبکهٔ محلی و پورت‌های گوش‌دادن دمون؛ `fetch_refresh` / `apply_refresh` از به‌روزرسانی تدریجی در پس‌زمینه بدون قفل پشتیبانی می‌کند.
- نگاشت پورت گیت‌وی: در شروع، گیت‌وی پیش‌فرض شناسایی شده و طبق RFC 6886 (NAT-PMP) / RFC 6887 (PCP) اجارهٔ UDP/TCP درخواست می‌شود؛ در پس‌زمینه بر اساس مدت اجاره تمدید و در زمان تخریب آزاد می‌گردد. هر درخواست با زمان‌بازگشت کوتاه همراه است و در نبود گیت‌وی یا در محیط CI، راه‌اندازی مسدود نمی‌شود.

### برقراری ارتباط، بازاستفاده و جابه‌جایی شبکه

- `boot_client_p2p` / `boot_server_p2p`: برقراری ارتباط نقطه‌به‌نقطهٔ دوپشتهٔ تک‌نشست و همگرایی گرم پرتزنی در پس‌زمینه.
- `boot_mux_client` / `mux_daemon_spray`: برقراری ارتباط چندنشستهٔ متن‌مخفی روی پورت مشترک دمون، پاشش هماهنگ NAT متقارن و باز شدن هم‌زمان TCP (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: پس از جابه‌جایی شبکه، با پورت UDP جدید کشف و انتقال نشست چندمسیرهٔ موجود انجام می‌شود.
