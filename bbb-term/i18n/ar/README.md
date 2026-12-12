# آلة حالة الطرفية، مزامنة الحالة والتنبؤ المحلي

`bbb-term` محرك طرفية بلا وقت تشغيل وبلا مدخلات ومخرجات خارجية، يتألف من محلّل VT500/xterm/OSC وخوارزمية فرق الشاشة وبروتوكول مزامنة الحالة (SSP) والتنبؤ التكيفي بالمفاتيح، ويعتمد على [autozstd](https://crates.io/crates/autozstd) و[mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) لإتمام الضغط والترميز.

تحوّل الخادم مخرجات الطرفية إلى حالة شبكة، ولا ينقل سوى لقطات فرق الشاشة، فيتمكن العميل من الوصول إلى صورة متطابقة حتى في حالة فقدان الحزم أو التجوّل أو شبكات عالية التأخير.

## الأداء

${ ./bench/overview.md }

## الاستخدام والواجهات

```rust
//! يعرض `SspHost` والمزامنة المقطّعة إلى `SspClient` وفرق الشاشة والتنبؤ المحلي بالدخل.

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

  // يطبّق العميل طابور المفاتيح ويؤمّن فورًا استجابة تنبؤية تكيفية على طبقة العرض المحلية
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // تعكس PTY البعيدة الأحرف وتغلّف مقاطع الحالة المضغوطة في SSP
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // يعيد العميل تجميع مقاطع الحالة ويصل بالتنبؤات المحلية المؤكّدة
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

  // يرمّز إطارات الحالة الزّخّية ويعيد تشغيلها محليًا، ثم يولّد سلاسل ANSI للتحكم لتجديد الطرفية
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

### تحليل الطرفية وشبكة الشاشة

- `VtParser::feed`: يفحص المقاطع القابلة للطباعة المتتالية في ASCII وسلاسل CSI / OSC / SGR / DECRQM / بروتوكول لوحة مفاتيح Kitty / نمط مؤشر `DECSCUSR` ويحدّث `Screen`؛ يتعامل مع مجموعات أحرف علامات التبويب في DEC ووضع الإدراج `IRM` ومواقع علامات تبويب مخصصة وضبط حدود `CUU`/`CUD` داخل مناطق التمرير، وكذلك أوضاع `?5` عرض معكوس و`?1007` شاشة بديلة و`?1048` حفظ المؤشر.
- `Screen`: يحافظ على مخزنين رئيسي وفرعي ومنطقة تمرير؛ كل خلية `Cell` ثابتة عند 8 بايت، والألوان تُخزَّن في `StyleTable` مشتركة على مستوى الشاشة، وشاشة 200×60 بحجم تقريبًا 96 KiB。
- عناقيد الرموز: تبقى العلامات النقطية المركّبة و`U+200D` الوصل الصفر العرض و`U+FE0F` المحدّد المتغيّر وأعلام المناطق سليمة في التحليل والفرق وعرض ANSI، ولا تُولَّد صفوف النصوص الصرفة ذاكرة إضافية.

### فرق الحالة وعرض سلاسل الطرفية

- `encode_diff_to_vec` / `decode_apply_diff`: ترميز وفكّ ترميز إطارات زخّية على مستوى المناطق المتغيرة في الصفوف مع أدنى تلميحات تمرير.
- `render_ansi`: يكتب مباشرةً في `Vec<u8>`، ويصدر أدنى تحديد موضع مؤشر وتبديل ألوان ومسح موضعي وسلاسل تكرار الأحرف `REP`؛ يُزامن `DECSCNM` العرض المعكوس و`?1007` الشاشة البديلة مع تغيير الأوضاع إلى الطرفية الخارجية。

### بروتوكول مزامنة الحالة والتنبؤ بالدخل

- `SspHost` / `SspClient`: توفر نافذة دمج مدتها 8 مللي ثانية، وتجزئة الإطارات مع إعادة الإرسال وفقًا لسرعة الخط، والتقارب في الإقرار، ومزامنة حجم الطرفية؛ وخلال فترة الإخراج المتزامن لـ `DEC 2026`، تُجمّع الإطارات الكاملة، وعند فقدان إطار ما، تُعاد إرساله أولًا من لقطة مؤكدة مسبقًا.
- `PredictionEngine`: يدعم أربعة أوضاع: `Adaptive` و`Always` و`Never` و`Experimental`. الإدراج داخل الصف والمسح الرجعي يزيحان النص بعد المؤشر بالكامل يمينًا أو يسارًا، وتتنازل صفوف الأحرف العريضة وعناقيد الرموز إلى الكتابة فوق؛ الأحرف الجديدة تُورث نمط الخلية اليسرى، وبعد تأكيد الخادم تُنتشر الأنماط الحقيقية. عدم التطابق يُبطل جيل التنبؤ ذاك والأجيال اللاحقة، وموارد مثل حقول كلمة المرور بلا انعكاس لا تُؤكَّد أبدًا؛ لا يُغلق التنبؤ قبل التأكيد (تأخّر)، ومع طول عدم التأكيد يُشعَر بتوقف عبر خط سفلي. يمكن لـ`StatusBanner` عرض شريط تنبيه بإعادة الاتصال وضعف الشبكة.

## تفاصيل تقييم الأداء

${ ./bench/detail.md }
