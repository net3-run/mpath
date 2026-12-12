# تمويه الحزم وفك التجميع المبني على `ihash`

`mpath-obfs` يوفّر لتعدد المسارات تخبيرًا خفيفًا للتدفق، وتحقّقًا من سلامة الوسم، وتوجيهًا للجلسات على منفذ مشترك بمستوى `O(1)`، ومع [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) يمكن تغليف أي رابط غير متزامن بلا نسخ صفر.

يقدّم البروتوكول رأسَي حزم ثابتَين: وضع التخبير الترددي `ihash` بحجم 20 بايت (`wire_sid(8) | nonce(8) | tag(4)`)، ووضع AEAD (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) بحجم 32 بايت (بإضافة وسم مصادقة 16 بايت)، وكلاهما يدعم فك تجميع الجلسات بمستوى `O(1)` على منفذ ثابت مشترك.

## مقارنة الأداء

${ ./bench/overview.md }

## الاستخدام والواجهات

```rust
//! توضيح تغليف `ObfsKey` في الموقع، والتعرّف على الجلسات بمستوى `O(1)`، وفك التغليف في الموقع.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // تخبير النص الصريح في الموقع وكتابة رأس التخبير ووسم التحقق في أول 20 بايت
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // مُعيد استخدام المنفذ المشترك يستخرج معرف الجلسة بمستوى O(1) دون الاحتفاظ بحالة الجلسة الكاملة
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // التحقق من الوسم وإعادة النص الصريح في الموقع
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

انظر الكود الكامل في [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` وتنسيق الإطارات

- `ObfsKey::from_uuid(uuid)`: مشتقة من UUID جلسة 16 بايت معرف توجيه الجلسة، وبذرة الوسم، وملح الأعداد العشوائية.
- `ObfsKey::peek_session_id(pkt)`: استرجاع `session_id()` من رأس 20 بايت دون فك تشفير الحمولة.
- `seal_in_place` / `seal_into`: في وضع `ihash` توليد nonce مُميّز للاتجاه، وتدفّق مفاتيح XOR، ووسم 32 بت؛ عند تفعيل AEAD في `ObfsMode` تتوفّر أيضًا `seal_aead_in_place` و`seal_aead256_in_place` و`seal_aegis_in_place`.
- `open_in_place` / `open_shift`: التحقق من معرف الجلسة ووسم 32 بت وإزالة التخبير في الموقع.
- `open_in_place_table`: إضافة على التحقّق المذكور أعلى وسم اتجاه وجدول إعادة تشغيل متعدد المرسلين، مناسب لإعادة استخدام خادم جدول واحد لمسارات التجوال لنفس الجلسة.

### غلاف الرابط `ObfsLink`

تنفيذ سمة `AsyncLink<B>` من [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- تُنَفَّذ عمليات الإرسال والاستقبال معالجةً في الموقع والتحقق داخل `OwnedBuf` المُعاد من المُستدعي، دون تخصيص ذاكرة كومة إضافية.
- `recv_meta_bytes` يفكّ التغليف في الموقع مباشرةً على `BytesMut`، وأجزاء GRO تشارك نفس كتلة ذاكرة الاستقبال؛ `try_recv_mmsg` بعد التحقق في الموقع يُسلِّم بلا نقل عبر `RxMeta::head` و`buf_idx`.
- عبر `new_aead` و`new_aead256` و`new_aead256_shared` و`new_aegis` يمكن تفعيل AES-128-GCM، أو AES-256-GCM اتجاهي بمفتاح دورة مشترك، أو AEGIS-128L، مع توفير `open_aead_in_place` و`open_aead256_in_place` و`open_aegis_in_place` بشكلٍ متناظر.
- جميع المنشئات تفعّل افتراضيًا التحقق من الاتجاه ونافذة إعادة تشغيل منزلقة 2048 بت؛ جدول إعادة التشغيل ينمو من 8 مُرسِلين حسب الحاجة، ليمتدّ تغطية تعدد مسارات الخادم واستكشاف الانفتاح. يُغلَق بـ `without_replay_guard` فقط عند قيام الطبقة العليا بتحقّق مماثل.
- جميع المنشئات تخصّص عبر `getrandom` معرف مُرسِل مستقل من 23 بت لكل رابط، لضمان عدم إعادة استخدام nonce بين مسارات الشقيقة لنفس الجلسة؛ `with_tx_ctr` يتجاوز فقط 40 بتًا سفليًا لرقم تسلسل الحزمة، ويعيد عند الاستنفاد `mpath_link::Error::NonceExhausted`.
- يمرّر قدرات `send_many` والإرسال المتكلّم Linux GSO من الرابط السفلي دون تعديل.

## تفاصيل تقييم الأداء

${ ./bench/detail.md }
