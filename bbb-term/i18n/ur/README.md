# ٹرمینل اسٹیٹ مشین، اسٹیٹ ہم آہنگی اور مقامی پیش‌گوئی

`bbb-term` ایک صفر رن ٹائم، بغیر خارجی I/O والا ٹرمینل انجن ہے جو VT500/xterm/OSC پارسر، اسکرین ڈفرینس الگورتھم، اسٹیٹ سنکرونائزیشن پروٹوکول (SSP) اور ایڈاپٹو کی پریڈکشن پر مشتمل ہے، اور کمپریشن اینکوڈنگ کے لیے [autozstd](https://crates.io/crates/autozstd) اور [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) استعمال کرتا ہے۔

سرور ٹرمینل آؤٹ پٹ کو گرڈ اسٹیٹ میں پارس کرتا ہے اور صرف اسکرین ڈفرینش اسناپ شاٹس منتقل کرتا ہے؛ کلائنٹ پیکٹ لوژ، رومنگ یا ہائی لیٹنسی نیٹ ورک میں بھی یکساں تصویر تک هم آہنگ ہو سکتا ہے۔

## کارکردگی

${ ./bench/overview.md }

## استعمال اور انٹرفیس

```rust
//! `SspHost`، `SspClient` تک فریگ سینکرونائزیشن، اسکرین ڈفرینس اور مقامی ان پٹ پریڈکشن کا مظاہرہ۔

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

  // کلائنٹ کی کو قطار میں ڈالتا ہے، اور فوری طور پر مقامی سکرین لیول پر ایڈاپٹو پریڈکٹڈ اکائے دکھاتا ہے
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // ریموٹ PTY کردار اکائے دکھاتا ہے، SSP کمپریسڈ اسٹیٹ فریگ پیکیج کرتا ہے
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // کلائنٹ اسٹیٹ فریگ کو دوبارہ منظم کرتا ہے، اور تصدیق شدہ مقامی پریڈکشن کو هم آہنگ کرتا ہے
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

  // اضافی اسٹیٹ فریمز کو اینکوڈ کرتا ہے اور مقامی طور پر پلے بیک کرتا ہے، پھر ANSI کنٹرول سیکوینسز جنریٹ کر کے ٹرمینل ریفریش کرتا ہے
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

### ٹرمینل پارسنگ اور اسکرین گرڈ

- `VtParser::feed`: ASCII مسلسل پرنٹ ایبل سیکشنز اور CSI / OSC / SGR / DECRQM / Kitty کی بورڈ پروٹوکول / `DECSCUSR` کرسر اسٹائل سیکوینسز اسکرین کرتا ہے اور `Screen` اپڈیٹ کرتا ہے؛ DEC ٹیب کاریکٹر سیٹس، `IRM` انسارٹ موڈ، کسٹم ٹیب اسٹاپس، اسکرول ریجنز میں `CUU`/`CUD` باؤنڈری کلیمپنگ، اور `?5` ریورس ویڈیو، `?1007` متبادل اسکرین، `?1048` کرسر سیو جیسے موڈز ہینڈل کرتا ہے۔
- `Screen`: پرائمری اور سیکنڈری بفرز اور اسکرول ریجنز برقرار رکھتا ہے؛ ہر `Cell` 8 بائٹس کا فکسڈ ہے، رنگ اسکرین شیئرڈ `StyleTable` میں محفوظ ہوتے ہیں، 200×60 اسکرین تقریباً 96 KiB ہے۔
- گرافیم کلسٹرز: کمبنگ ڈائی اکریٹکس، `U+200D` زیرو ود جائنر، `U+FE0F` ویری ایشن سلیکٹر اور ریجنل فلیگز پارسنگ، ڈفرینس کیلکولیشن اور ANSI رینڈرنگ میں مکمل رہتے ہیں، پیور ٹیکسٹ لائنز اضافی میموری مختص نہیں کرتیں۔

### اسٹیٹ ڈفرینس اور ٹرمینل سیکوینس رینڈرنگ

- `encode_diff_to_vec` / `decode_apply_diff`: لائن لیول ڈائری ریجنز اور مینیمم اسکرول ہنٹس والی انکرمنٹل فریمز کی اینکوڈ/ڈیکوڈ۔
- `render_ansi`: براہ راست `Vec<u8>` میں لکھتا ہے، صرف مینیمم کرسر پوزیشننگ، کلر سوئچنگ، لاکل ایسس اور دہرائے گئے کردار `REP` سیکوینسز آؤٹ پٹ کرتا ہے؛ `DECSCNM` ریورس ویڈیو اور `?1007` متبادل اسکرین موڈ تبدیلی کے ساتھ اوپر ٹرمینل تک سنکرونائز ہوتے ہیں۔

### اسٹیٹ سنکرونائزیشن پروٹوکول اور ان پٹ پریڈکشن

- `SspHost` / `SspClient`: 8 ms مریج ونڈو، لائن سپیڈ بیک آف رٹرانسمیشن فریگمنٹیشن، اکلنجزم کنورجنس اور ٹرمینل سائز سنکرونائزیشن فراہم کرتا ہے؛ `DEC 2026` سنکرونس آؤٹ پٹ کے دوران پوری فریم ایگریگیٹ ہوتی ہے، فریم لوژ کے بعد تصدیق شدہ اسناپ شاٹ سے دوبارہ بھیجنے پر ترجیح دی جاتی ہے۔
- `PredictionEngine`: `Adaptive`، `Always`، `Never`، `Experimental` چار موڈز سپورٹ کرتا ہے۔ ان لائن انسرشن اور بیک اسپیس کرسر کے بعد کے متن کو مکمل طور پر دائیں یا بائیں شفٹ کرتے ہیں، وائیڈ کاریکٹرز اور گرافیم کلسٹر والی لائنز اوور رائٹ میں تبدیل ہو جاتی ہیں؛ ن

## کارکردگی معیارات کی تفصیل

${ ./bench/detail.md }
