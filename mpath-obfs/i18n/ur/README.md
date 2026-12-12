# `ihash` پر مبنی پیکیٹ آفکیوشن اور ڈی مولٹ پلیکسنگ

`mpath-obfs` ملٹی پیث ٹرانسمیشن کے لیے لائٹ ویٹ اسٹریم آفکیوشن، ٹیگ انٹیگرٹی ویریفکیشن اور شیئرڈ پورٹ `O(1)` سیشن راؤٹنگ فراہم کرتا ہے، [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) کے ہمراہ کسی بھی زیرو کاپی ایسنک لینک کو براہ راست وراپ کر سکتا ہے۔

پروٹوکول دو مقررہ پیکیٹ ہیڈرز فراہم کرتا ہے: `ihash` اسٹریم آفکیوشن موڈ 20 بائٹ (`wire_sid(8) | nonce(8) | tag(4)`)، AEAD موڈ (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) 32 بائٹ (اضافی طور پر 16 بائٹ آٹھینٹکیشن ٹیگ)، دونوں شیئرڈ مقررہ پورٹ کے تحت `O(1)` سیشن ڈی مولٹ پلیکسنگ سپورٹ کرتے ہیں۔

## کارکردگی کا موازنہ

${ ./bench/overview.md }

## استعمال اور انٹرفیس

```rust
//! `ObfsKey` کی ان پلیس سیلنگ، `O(1)` سیشن شناخت اور ان پلیس اوپننگ کی نمائش۔

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // ان پلیس میں پلین ٹیکسٹ کو آفکیوٹ کر کے پہلے 20 بائٹ میں آفکیوشن ہیڈر اور چیک سوٹم ٹیگ لکھنا
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // شیئرڈ پورٹ ری میولکسیئر کو مکمل سیشن اسٹیٹ کے بغیر ہی O(1) میں سیشن آئی ڈی خارج کرنے کی صلاحیت ہے
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // ٹیگ کی تصدیق کرنا اور ان پلیس میں پلین ٹیکسٹ سلکسٹ بحال کرنا
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

مکمل کوڈ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs) میں دیکھیں۔

### `ObfsKey` اور فریم فارمیٹ

- `ObfsKey::from_uuid(uuid)` : 16 بائٹ سیشن UUID سے سیشن راؤٹنگ آئی ڈی، ٹیگ سیڈ اور رینڈم نمبر سیل ڈیرو کرنا۔
- `ObfsKey::peek_session_id(pkt)` : 20 بائٹ پیکیٹ ہیڈر سے بغیر لوڈ ڈی کرپٹ کرنے کے `session_id()` بحال کرنا۔
- `seal_in_place` / `seal_into` : `ihash` موڈ میں سمت کی شناخت والی nonce، ایکسار کلے اسٹریم اور 32 بیٹ ٹیگ جنریٹ کرنا؛ `ObfsMode` میں AEAD آن کرنے پر `seal_aead_in_place`، `seal_aead256_in_place` اور `seal_aegis_in_place` بھی دستیاب ہیں۔
- `open_in_place` / `open_shift` : سیشن آئی ڈی اور 32 بیٹ ٹیگ کی تصدیق کرنا اور ان پلیس ڈی آفکیوشن کرنا۔
- `open_in_place_table` : اوپر بیان کردہ تصدیق کے علاوہ سمت بیت اور ملٹی سنڈر ری پلی ٹیبل شامل کرنا، جو سروس اینڈ پر ایک ہی سیشن کے روئمنگ پتھوں کے لیے ایک ٹیبل کی از سر نو استعمال کے لیے موزوں ہے۔

### `ObfsLink` لینک وراپر

[mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) کا `AsyncLink<B>` ٹریٹ افعال:

- بھیجنا اور وصول کرنا کال ایف کئے گئے `OwnedBuf` کے اندر ان پلیس پراسیسنگ اور تصدیق کے ساتھ مکمل ہوتا ہے، بغیر کسی اضافی ہی,buf ایلاکیٹیشن کے۔
- `recv_meta_bytes` براہ راست `BytesMut` پر ان پلیس آن پیک کرنا، GRO سیکشنز ایک ہی ریسیو میموری شیئر کرتے ہیں؛ `try_recv_mmsg` ان پلیس ویلیڈیشن کے بعد `RxMeta::head` اور `buf_idx` کے ذریعے زیرو کاپی ڈیلیوری کرتا ہے۔
- `new_aead`، `new_aead256`، `new_aead256_shared` اور `new_aegis` کے ذریعے AES-128-GCM، شیئرڈ رائنڈ کل کے ساتھ سمتی AES-256-GCM یا AEGIS-128L فعال کیا جا سکتا ہے، اور متناظر طور پر `open_aead_in_place`، `open_aead256_in_place` اور `open_aegis_in_place` فراہم ہیں۔
- تمام کنسٹرکٹرز پہلے سے سمت کی تصدیق اور 2048 بیٹ سلائیڈنگ ری پلی ونڈو فعال رکھتے ہیں؛ ری پلی ٹیبل 8 سنڈرز سے شروع ہو کر ضرورت کے مطابق بڑھتا ہے، سروس اینڈ کی ملٹی پیث اور ہول پرنگ پراپوئسنگ فی آؤٹ کو کور کرتا ہے۔ صرف اسی صورت میں جب اوپر کی تہ میں ہمہ معیار تصدیق ہو چکی ہو، تب `without_replay_guard` سے بند کریں۔
- تمام کنسٹرکٹرز `getrandom` کے ذریعے ہر لینک کے لیے الگ 23 بیٹ ٹرانسمیٹر آئی ڈی مختص کرتے ہیں، تاکہ ایک ہی سیشن کے بھائی پتھ nonce کی از سر نو استعمال نہ کریں؛ `with_tx_ctr` صرف نچلے 40 بیٹ پیکیٹ نمبر کو اوور رائیٹ کرتا ہے، ختم ہونے پر `mpath_link::Error::NonceExhausted` واپس کرتا ہے۔
- بنیادی لینک کی `send_many` اور Linux GSO بیلکٹ ٹرانسمیشن کی صلاحیت کو براہ راست آگے بھیجتا ہے۔

## کارکردگی کی تجزیاتی تفصیلات

${ ./bench/detail.md }
