# ماشین حالت ترمینال، همگام‌سازی حالت و پیش‌بینی محلی

`bbb-term` یک موتور ترمینال با زمان اجرای صفر و بدون ورودی/خروجی خارجی است که از پارسر VT500/xterm/OSC، الگوریتم تفاوت تصویر، پروتکل همگام‌سازی حالت (SSP) و پیش‌بینی تطبیقی کلیدها تشکیل شده و از [autozstd](https://crates.io/crates/autozstd) و [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) برای فشرده‌سازی و کدگذاری بهره می‌برد.

سرور خروجی ترمینال را به حالت شبکه‌ای تجزیه کرده و تنها اسنپ‌شات تفاوت تصویر را منتقل می‌کند؛ کلاینت در شرایط افت بسته، گامشویی یا شبکه با تأخیر بالا همچنان به تصویر یکدست همگرا می‌شود.

## کارایی

${ ./bench/overview.md }

## استفاده و رابط

```rust
//! نمونه‌سازی `SspHost`، همگام‌سازی قطعه‌ای به `SspClient`، تفاوت تصویر و پیش‌بینی ورودی محلی.

use std::time::{Duration, Instant};

use bbb_term::{
  PredictMode, PredictionEngine, Screen, SspClient, SspHost, decode_apply_diff, encode_diff_to_vec,
  render_ansi,
};
use mpath_codec::Reader;

fn main() -> aok::Result<()> {
  let start = Instant::now();
  let mut host = SspHost::new(80, 24);
  let mut client = SspClient::new(80, 24);
  let mut pred = PredictionEngine::new(PredictMode::Adaptive);
  pred.update_srtt(Duration::from_millis(60));

  // کلاینت کلیدها را در صف قرار می‌دهد و فوراً در لایه تصویر محلی پیش‌بینی تطبیقی نمایش می‌دهد
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // PTY دوردست کاراکترها را بازتاب می‌کند و قطعات فشرده حالت SSP را بسته‌بندی می‌کند
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // کلاینت قطعات حالت را بازسازی کرده و پیش‌بینی‌های محلی تأییدشده را همگرا می‌کند
  let mut latest_ack = 0;
  for pkt in frag_li {
    if let Some(upd) = client.on_wire_fragment(&pkt)? {
      latest_ack = upd.echo_ack;
    }
  }
  pred.cull(
    client.screen(),
    latest_ack,
    start + Duration::from_millis(30),
  );

  // کدگذاری فریم‌های افزایشی حالت و پخش محلی، سپس تولید دنباله‌های کنترلی ANSI برای تازه‌سازی ترمینال
  let mut wire = Vec::new();
  encode_diff_to_vec(Some(&prev), client.screen(), &mut wire)?;
  let mut synced = prev.clone();
  decode_apply_diff(&mut synced, &mut Reader::new(&wire))?;

  let mut ansi = Vec::new();
  render_ansi(Some(&prev), &synced, &mut ansi);
  assert!(!ansi.is_empty());
  Ok(())
}
```

### تجزیه ترمینال و شبکه تصویر

- `VtParser::feed`: اسکن زنجیره‌های قابل چاپ پیوسته ASCII و دنباله‌های CSI / OSC / SGR / DECRQM / پروتکل کیبورد Kitty / سبک نشانگر `DECSCUSR` و به‌روزرسانی `Screen`؛ پردازش مجموعه‌حروف تب DEC، حالت درج `IRM`، مواضع تب سفارشی، محدودسازی مرزی `CUU`/`CUD` در ناحیه اسکرول، و حالت‌هایی مانند `?5` نمایش معکوس، `?1007` اسکرول متناوب و `?1048` ذخیره نشانگر.
- `Screen`: نگهداری بافر اصلی و پشتیبان و ناحیه اسکرول؛ هر خانه `Cell` ثابت ۸ بایت است، رنگ‌ها در `StyleTable` مشترک بین صفحه‌ها ذخیره می‌شوند؛ صفحه ۲۰۰×۶۰ حدود ۹۶ KiB را اشغال می‌کند.
- خوشه گلیف: حروف ترکیبی صوت‌نویسی، اتصال پهنای‌صفر `U+200D`، انتخاب‌کننده متغیر `U+FE0F` و پرچم‌های منطقه‌ای در تجزیه، محاسبه تفاوت و رندر ANSI یکپارچه باقی می‌مانند؛ خطوط متن خالص حافظه اضافی تخصیص نمی‌دهند.

### تفاوت حالت و رندر دنباله‌های ترمینال

- `encode_diff_to_vec` / `decode_apply_diff`: کدگذاری و رمزگشایی فریم‌های افزایشی شامل مناطق کثیف سطری و حداقل اسکرول مورد نیاز.
- `render_ansi`: نوشتن مستقیم در `Vec<u8>`، صرفاً خروجی حداقلی موقعیت‌سازی نشانگر، جابه‌جایی رنگ، پاک‌سازی موضعی و دنباله تکرار کاراکتر `REP`؛ نمایش معکوس `DECSCNM` و اسکرول متناوب `?1007` با تغییر حالت به ترمینال بیرونی همگام می‌شوند.

### پروتکل همگام‌سازی حالت و پیش‌بینی ورودی

- `SspHost` / `SspClient`: ارائه پنجره ادغام ۸ میلی‌ثانیه، قطعه‌بندی فریم‌ها با بازفرست تطبیقی بر اساس سرعت خط، همگرا شدن تأیید و همگام‌سازی اندازه ترمینال؛ در حین خروجی همگام `DEC 2026` کل فریم یکپارچه می‌شود و پس از افت فریم، اولویت با بازفرست از اسنپ‌شات تأییدشده است.
- `PredictionEngine`: چهار حالت `Adaptive`، `Always`، `Never` و `Experimental` را پشتیبانی می‌کند. درج درون خط و بک‌اسپیس متن پس از نشانگر را به‌صورت کامل به چپ یا راست جابه‌جا می‌کند؛ در خطوط حاوی کاراکتر پهن یا خوشه گلیف، رفتار به پوشش تقلیل می‌یابد؛ کاراکتر جدید سبک سلول چپ را می‌پذیرد و پس از تأیید سرور، سبک واقعی منتشر می‌شود. عدم تطابق صرفاً نسل فعلی پیش‌بینی و نسل‌های بعدی را باطل می‌کند؛ در سناریوهای بدون بازتاب مانند کادر رمز عبور، تأیید هرگز انجام نمی‌شود؛ پیش از تأیید، پیش‌بینی بسته نمی‌شود (هستِریسی) و در صورت تأخیر طولانی، با خط زیرین ناهماهنگی را نشان می‌دهد. `StatusBanner` نوار اعلان اتصال مجدد و شبکه ضعیف را رندر می‌کند.

## جزئیات ارزیابی کارایی

${ ./bench/detail.md }
