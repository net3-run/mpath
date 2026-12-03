# ترميز وفك ترميز ثنائي خفيف

تقدّم حزمة `mpath-codec` بدائيات ترميز وفك ترميز مكتوبة يدوياً بترتيب big-endian لبروتوكولات النقل: أعداد صحيحة بطول ثابت، أعداد LEB128 المتغيرة الطول القياسية، أعداد RFC 9000 QUIC المتغيرة الطول ببادئة من بيتين، بالإضافة إلى `Reader` يدعم الشرائح بدون نسخ.

تُربط الأنواع المخصّصة عبر سمتي `Encode` / `Decode`، دون الاعتماد على أطر عمل التسلسل أو تخصيص مخازن مؤقتة وسيطة.

## الاستخدام والواجهة

```rust
//! يعرض الترميز وفك الترميز ذهاباً وإياباً عبر Writer/Reader مع أعداد QUIC المتغيرة الطول.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // كتابة عدد LEB128 المتغير الطول القياسي وسلسلة نصية
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // القراءة بدون نسخ من المخزن المؤقت نفسه
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // عدد متغير الطول ببادئة بيتين وفق RFC 9000 QUIC
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` و`Decode`

تكتب `Encode::encode(&self, w: &mut Writer)` إلى مخزن المؤقت لدى المُنادي؛ وتقرأ `Decode::decode(&mut Reader)` من شريحة.

تم التنفيذ للأعداد الصحيحة بطول ثابت، و`bool`، و`&str` / `String`، و`&[u8]` / `Vec<u8>`، و`[u8; N]`، و`Option<T>`، والأزواج الثنائية. تُسبق سلاسل البايتات والنصوص بطول LEB128؛ وتُوسم `Option` بقيمة `0` / `1`؛ والأعداد الصحيحة بترتيب big-endian دائماً.

يفكّ `decode_exact` الشريحة كاملةً ويرفض البايتات المتبقية. عند تفعيل سمة `bytes`، يُضاف دعم لنوع `Bytes`.

### `Writer` و`Reader`

تكتب `Writer::new(&mut [u8])` إلى مخزن مؤقت ثابت؛ وتُرجع `BufferFull` عند تجاوز الحدود. تُستخدم `position` / `rewind` للتعبئة الخلفية أو إعادة الكتابة، ويمكن لـ`fill_u32_be` كتابة الطول في مكان محجوز مسبقاً. تُرجع `finish` الشريحة المكتوبة.

تقرأ `Reader::new(&[u8])` بدون نسخ. تُرجع `take(n)` شريحة مقترضة، وتأخذ `take_rest` الجزء المتبقي، وتنسخ `array::<N>()` مصفوفة بطول ثابت، وتُتقدّم `skip`. تُستخدم `position` / `remaining` / `is_empty` للتحقق من الحدود.

### الأعداد المتغيرة الطول

يحسب `varint::encoded_len` عدد بايتات LEB128؛ وتكتب/تقرأ `Writer::varint` و`Reader::varint`، مع رفض فك الترميز غير الأقصر.

تعامل `varint::encode_quic` / `decode_quic` مع صيغة بادئة الطول من بيتين وفق RFC 9000، وتُرجع `quic_len` عدد البايتات المطلوبة (1 أو 2 أو 4 أو 8)، وتُمثّل `QUIC_MAX` القيمة العظمى.

### دوال مساعدة

- `encode_vec` / `decode_vec`: ترميز وفك ترميز متجهات ببداية طول بلا حدٍّ أقصى؛ ويُقيَّد سعة فك الترميز بالبايتات المتبقية.
- `encode_slice` / `decode_vec_bounded`: للسيناريوهات التي تتطلب حداً أقصى صريحاً؛ ويُقيَّد فك الترميز بـ`max_len` والبايتات المتبقية معاً.
- `encode_to_vec`: تكتب إلى مخزن مؤقت جديد معيّن، وعند مواجهة `BufferFull` يتضاعف تلقائياً.
- `encode_u32_framed`: تكتب دفعة واحدة على الصيغة `[u32_be الطول | الحمولة]`.
- `encode_vec_uninit`: تكتب مباشرةً في سعة غير مُهيّأة لتجنّب مسح الصفر.
