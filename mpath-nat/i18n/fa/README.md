# طبقه‌بندی رفتارهای NAT و رمزگذاری/رمزگشایی STUN

`mpath-nat` یک کتابخانه بدون ورودی/خروجی برای تشخیص NAT است: آدرس‌های نگاشت‌شدهٔ به‌دست‌آمده از آزمایش‌های STUN را در ۹ نوع رفتار NAT دسته‌بندی می‌کند و بر اساس جابه‌جایی پورت تشخیص می‌دهد که آیا NAT متقارن قابل‌پیش‌بینی است و آیا می‌توان مستقیماً برای ایجاد اتصال از آن عبور کرد.

همین crate همچنین رمزگذاری/رمزگشایی بسته‌های Binding STUN مطابق RFC 5389، تجزیه بسته‌های نگاشت پورت NAT-PMP و PCP و محاسبات EWMA و تأخیر هجینگ را برای آزمایش‌های هم‌زمان فراهم می‌کند.

## استفاده و رابط‌ها

```rust
//! نمایش رمزگذاری/رمزگشایی بسته Binding STUN و طبقه‌بندی رفتار NAT.

use std::{error::Error, net::SocketAddr};

use mpath_nat::{NatClassifier, NatProbeInput, NatType, StunReq, StunResp};

fn main() -> Result<(), Box<dyn Error>> {
  let tx_id = [7u8; 12];
  let req = StunReq {
    tx_id,
    change_ip: true,
    change_port: false,
    add_fingerprint: true,
  };

  // درخواست را رمزگذاری و بازخوانی کنید و مطابقت FINGERPRINT و فیلدها را بررسی کنید
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // پاسخ حاوی آدرس نگاشت‌شده را بسازید و رمزگشایی کنید
  let mapped: SocketAddr = "203.0.113.10:41000".parse()?;
  let resp = StunResp {
    tx_id,
    mapped: Some(mapped),
    other: None,
    add_fingerprint: true,
  };
  let rlen = resp.encode_to(&mut raw)?;
  let got = StunResp::decode_from(&raw[..rlen])?;
  assert_eq!(got.mapped, Some(mapped));

  // بر اساس مشاهدات، رفتار NAT را تعیین کنید: نگاشت ثابت مانده و پاسخی مبنی بر تغییر IP/پورت دریافت نشده است
  let report = NatClassifier::classify(&NatProbeInput {
    local_addr: Some("192.168.1.2:5000".parse()?),
    mapped_primary: Some(mapped),
    mapped_other: Some(mapped),
    ..Default::default()
  });
  println!("{:?} stride={}", report.nat, report.stride);
  assert_eq!(report.nat, NatType::PortRestricted);
  Ok(())
}
```

کد کامل در [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs) موجود است.

### `NatType`

یک enum با ۹ مقدار که با RFC 5780 و NAT متقارن دارای گام پیش‌بینی‌پذیر هم‌تراز است:

- `OpenInternet`: آدرس عمومی محلی با آدرس نگاشت‌شده یکسان است.
- `NoPat`: IP عمومی است، اما پورت به‌صورت ۱:۱ بازنویسی شده است.
- `FullCone`، `Restricted` و `PortRestricted`: انواع NAT مخروطی با نگاشت مستقل از مقصد هستند و تفاوتشان در شرایط فیلتر ورودی است.
- `Symmetric`: پورت نگاشت‌شده با تغییر آدرس مقصد تغییر می‌کند و جابه‌جایی آن قابل‌پیش‌بینی نیست.
- `SymUdpFirewall`: فقط مقصدی را مجاز می‌داند که قبلاً خروجی از آن ثبت شده باشد؛ خود نگاشت با تغییر مقصد تغییر نمی‌کند.
- `SymmetricEasyInc` و `SymmetricEasyDec`: پورت با گام ثابت مثبت یا منفی افزایش می‌یابد؛ قابل‌پیش‌بینی است و می‌توان از آن برای پاشش پورت استفاده کرد.

کمک‌کننده‌های تشخیص: `is_open`، `is_cone`، `is_easy_sym` و `is_symmetric`. برای سریال‌سازی از `as_u8` / `from_u8` استفاده می‌شود و `Encode` / `Decode` را پیاده‌سازی می‌کنند.

### `NatClassifier`

`NatProbeInput` تمام مشاهدات خام یک آزمایش را دریافت می‌کند:

- `local_addr`: آدرس بایند محلی.
- `mapped_primary`: آدرس خارجی گزارش‌شده توسط نقطهٔ انتهایی اصلی STUN.
- `mapped_other`: نگاشت به‌دست‌آمده از درخواست نقطهٔ انتهایی دوم STUN برای همان socket محلی.
- `mapped_stun_li`: چندین نگاشت مستقل STUN که به ترتیب درخواست ثبت شده‌اند.
- `recv_change_ip_port` و `recv_change_port`: مشخص می‌کنند که آیا بسته‌های برگشتی RFC 5780 با تغییر IP یا تغییر پورت به مقصد رسیده‌اند.
- `port_sample_li`: پورت‌های نگاشت‌شده حاصل از چندین بایند متوالی که برای استنتاج گام تغییر استفاده می‌شوند.

`NatClassifier::classify(&input)` مقدار `NatReport { nat, mapped, stride }` را برمی‌گرداند. `stride` گام پورت استنتاج‌شده است و اگر استنتاج ممکن نباشد، مقدار آن ۰ است.

### بسته‌های STUN

`StunReq` یک Binding Request را نشان می‌دهد و فیلدهای آن عبارت‌اند از `tx_id` ۱۲ بایتی، `change_ip`، `change_port` و `add_fingerprint`. تابع `encode_to(&mut buf)` بسته را در بافر می‌نویسد و طول آن را برمی‌گرداند؛ `decode_from(pkt)` magic cookie و FINGERPRINT را بررسی می‌کند. `StunResp` دو نقطهٔ انتهایی اختیاری `mapped` و `other` را حمل می‌کند و رابط‌های رمزگذاری/رمزگشایی آن یکسان است.

### نگاشت پورت

- `MapRequest` + `MapProtocol`: تابع `encode_natpmp` درخواست NAT-PMP و تابع `encode_pcp` درخواست PCP تولید می‌کند.
- `decode_natpmp_map` / `decode_pcp_map`: پاسخ را تجزیه کرده و `MapLease` یا `PcpMapResponse` را به دست می‌آورند.
- `renew_after_sec`: بر اساس مدت اجاره، زمان تمدید را محاسبه می‌کند.

### تخمین تأخیر

`EwmaRtt` با `record_ok(rtt_us)` نمونه‌های موفق را ترکیب می‌کند (آلفا برابر با ۱/۴)، با `record_fail(now_ns)` به‌صورت نمایی زمان بازگشت را افزایش داده و وارد حالت خنک‌سازی می‌شود و `in_cooldown` وضعیت خنک‌سازی را بررسی می‌کند.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` مقدار p75 از RTT را در ۱٫۵ ضرب کرده و در محدودهٔ تعیین‌شده قرار می‌دهد تا به‌عنوان تأخیر هجینگ برای درخواست‌های هم‌زمان استفاده شود؛ اگر نمونه‌ای وجود نداشته باشد، `fallback` را برمی‌گرداند.

### crateهای مرتبط

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): خواندن/نوشتن داده‌های باینری و `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): استفاده از نتایج طبقه‌بندی برای انتخاب استراتژی عبور از NAT.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): شبیه‌سازی یک دروازهٔ NAT با ۹ حالت.
