# ہلکا پھلکا بائنری کوڈیک

`mpath-codec` ٹرانسمیشن پروٹوکول کے لیے ہاتھ سے لکھے گئے بگ اینڈیان کوڈنگ/ڈیکوڈنگ پرائمیریز فراہم کرتا ہے: مقررہ لمبائی کے عدد، معیاری LEB128 متغیر لمبائی کے عدد، RFC 9000 QUIC دو بٹ پیش بندی والا متغیر لمبائی عدد، اور زیرو کاپی سلک کرنے والے `Reader` کی سہولت۔

`Encode` / `Decode` ٹریٹس کے ذریعے خود ساختہ انواع کو شامل کریں؛ سیریلائزیشن فریم ورک پر انحصار نہیں، اور درمیانی بفر بھی متعین نہیں کیا جاتا۔

## استعمال اور انٹرفیس

```rust
//! Writer/Reader کی گھومنے والی کوڈنگ/ڈیکوڈنگ اور QUIC متغیر لمبائی عدد کا مظاہرہ۔

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // معیاری LEB128 متغیر لمبائی عدد اور متن لکھنا
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // اسی بفر سے زیرو کاپی پڑھنا
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC دو بٹ پیش بندی والا متغیر لمبائی عدد
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` اور `Decode`

`Encode::encode(&self, w: &mut Writer)` کالر کے بفر میں لکھتا ہے؛ `Decode::decode(&mut Reader)` سلک سے پڑھتا ہے۔

مقررہ لمبائی کے عدد، `bool`، `&str` / `String`، `&[u8]` / `Vec<u8>`، `[u8; N]`، `Option<T>` اور ٹیو کے لیے عملدرآمد موجود ہے۔ بائٹسٹرنگ اور متن سے پہلے LEB128 لمبائی لکھی جاتی ہے؛ `Option` میں `0` / `1` نشان لگایا جاتا ہے؛ عدد ہمیشہ بگ اینڈیان ہوتے ہیں۔

`decode_exact` پورا سلک ڈیکوڈ کرتا ہے اور چھوڑے ہوئے بائٹس کو مسترد کرتا ہے۔ `bytes` خصوصیت فعال کرنے پر اضافی طور پر `Bytes` کی سہولت ملتی ہے۔

### `Writer` اور `Reader`

`Writer::new(&mut [u8])` مقررہ بفر سے لکھتا ہے، حد سے باہر `BufferFull` واپس کرتا ہے؛ `position` / `rewind` بیک فیل یا دوبارہ لکھنے کے لیے، `fill_u32_be` متعین مقام پر لمبائی پورا کر سکتا ہے۔ `finish` لکھے گئے سلک کو واپس کرتا ہے۔

`Reader::new(&[u8])` زیرو کاپی پڑھتا ہے۔ `take(n)` باہری سلک واپس کرتا ہے، `take_rest` باقی حصہ لیتا ہے، `array::<N>()` مقررہ لمبائی کی میز کی کاپی کرتا ہے، `skip` آگے بڑھاتا ہے۔ `position` / `remaining` / `is_empty` حدود کی شناخت کے لیے۔

### متغیر لمبائی کے عدد

`varint::encoded_len` LEB128 بائٹس کی تعداد کا حساب لگاتا ہے؛ `Writer::varint` اور `Reader::varint` لکھنے اور پڑھنے کے لیے ہیں، ڈیکوڈنگ غیر مختصر ترین کوڈنگ کو مسترد کرتی ہے۔

`varint::encode_quic` / `decode_quic` RFC 9000 کی دو بٹ لمبائی پیش بندی فارمیٹ کو پروسیس کرتے ہیں، `quic_len` درکار بائٹس کی تعداد واپس کرتا ہے (1، 2، 4 یا 8)، `QUIC_MAX` زیادہ سے زیادہ قدر ہے۔

### معاون فنکشنز

- `encode_vec` / `decode_vec`：تعداد کی حد کے بغیر پیش بندی والا ویکٹر کوڈنگ/ڈیکوڈنگ؛ ڈیکوڈنگ کی گنجائش باقی بائٹس سے محدوڈ ہے۔
- `encode_slice` / `decode_vec_bounded`：خاموش حد درکار سیٹنگز میں، ڈیکوڈنگ `max_len` اور باقی بائٹس دونوں سے محدوڈ ہے۔
- `encode_to_vec`：نئی تقسیم کردہ بفر میں لکھتا ہے، `BufferFull` ملنے پر خودکار طور پر دوگنا کرتا ہے۔
- `encode_u32_framed`：ایک بار میں `[u32_be لمبائی | لوڈ]` لکھ دیتا ہے۔
- `encode_vec_uninit`：سرکٹ طور پر غیر ابتدائی گنجائش پر لکھتا ہے، صفر کرنے سے بچتا ہے۔
