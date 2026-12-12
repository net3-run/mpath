# مخدوش‌سازی و تفکیک مجدد بسته‌ها بر پایه `ihash`

`mpath-obfs` برای انتقال چندمسیره، مخدوش‌سازی سبک‌وزن جریان، اعتبارسنجی یکپارچگی برچسب و مسیریابی نشست‌ها با پورت مشترک در زمان `O(1)` فراهم می‌کند و در ترکیب با [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) می‌تواند مستقیماً هر لینک غیرهمزمانِ بدون کپی را پوشش دهد.

این پروتکل دو نوع سرآیند ثابت ارائه می‌دهد: حالت مخدوش‌سازی جریان `ihash` دارای سرآیند ۲۰ بایتی (`wire_sid(8) | nonce(8) | tag(4)`) است و حالت AEAD (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) دارای سرآیند ۳۲ بایتی است که ۱۶ بایت برچسب اعتبارسنجی نیز همراه دارد. هر دو حالت، تفکیک مجدد نشست‌ها در زمان `O(1)` را زیر پورت ثابت مشترک پشتیبانی می‌کنند.

## مقایسه عملکرد

${ ./bench/overview.md }

## استفاده و رابط‌ها

```rust
//! نمایش بسته‌بندی درجاِ `ObfsKey`، شناسایی نشست در زمان `O(1)` و بازپک‌کردن درجا.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // مخدوش‌سازی متن ساده درجا و نوشتن سرآیند مخدوش‌شده و برچسب اعتبارسنجی در ۲۰ بایت نخست
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // چندراه‌کننده پورت مشترک می‌تواند بدون نگهداری وضعیت کامل نشست، شناسه نشست را در زمان O(1) استخراج کند
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // اعتبارسنجی برچسب و بازگرداندن برش متن ساده درجا
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

کد کامل را در [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs) ببینید.

### `ObfsKey` و قالب فریم

- `ObfsKey::from_uuid(uuid)`: از UUID ۱۶ بایتی نشست، شناسه مسیریابی نشست، بذر برچسب و نمک شمارنده تصادفی مشتق می‌کند.
- `ObfsKey::peek_session_id(pkt)`: بدون رمزگشایی بار مفید، `session_id()` را از سرآیند ۲۰ بایتی بازیابی می‌کند.
- `seal_in_place` / `seal_into`: در حالت `ihash`، شمارنده متمایزکننده جهت، جریان کلیدِ XOR و برچسب ۳۲ بیتی تولید می‌کنند؛ هنگام فعال‌شدن AEAD توسط `ObfsMode`، توابع `seal_aead_in_place`، `seal_aead256_in_place` و `seal_aegis_in_place` نیز در دسترس قرار می‌گیرند.
- `open_in_place` / `open_shift`: شناسه نشست و برچسب ۳۲ بیتی را اعتبارسنجی کرده و مخدوش‌سازی را درجا لغو می‌کنند.
- `open_in_place_table`: علاوه بر اعتبارسنجی‌های فوق، بیت جهت و جدول تکرارسازی چندفرستنده را نیز اضافه می‌کند و برای سرویس‌دهنده‌ای مناسب است که برای مسیرهای گشت‌وگذار یک نشست، از یک جدول مشترک استفاده می‌کند.

### پوشش‌دهنده لینک `ObfsLink`

ویژگی `AsyncLink<B>` از [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) را پیاده‌سازی می‌کند:

- فرآیندهای دریافت و ارسال درون `OwnedBuf` ارائه‌شده توسط فراخواننده انجام شده و درجا پردازش و اعتبارسنجی می‌شوند، بدون تخصیص بافر اضافی در heap.
- `recv_meta_bytes` مستقیماً روی `BytesMut` بازپک درجا انجام می‌دهد و بخش‌های GRO از یک حافظه دریافتی مشترک استفاده می‌کنند؛ `try_recv_mmsg` پس از اعتبارسنجی درجا، داده‌ها را بدون جابه‌جایی از طریق `RxMeta::head` و `buf_idx` تحویل می‌دهد.
- از طریق `new_aead`، `new_aead256`، `new_aead256_shared` و `new_aegis` می‌توان AES-128-GCM، AES-256-GCM جهت‌دار با کلیدهای چرخشی مشترک یا AEGIS-128L را فعال کرد و توابع متناظر `open_aead_in_place`، `open_aead256_in_place` و `open_aegis_in_place` در دسترس قرار می‌گیرند.
- تمام سازنده‌ها به‌طور پیش‌فرض اعتبارسنجی جهت و پنجره لغزنده تکرارسازی ۲۰۴۸ بیتی را فعال می‌کنند؛ جدول تکرارسازی از ۸ فرستنده به‌صورت دلخواه گسترش می‌یابد و fanout چندمسیری و اکتشاف NAT traversal سرویس‌دهنده را پوشش می‌دهد. تنها در صورتی که لایه بالاتر نیز اعتبارسنجی مشابهی انجام داده باشد، باید با `without_replay_guard` آن را غیرفعال کرد.
- تمام سازنده‌ها با استفاده از `getrandom` برای هر لینک، شناسه فرستنده ۲۳ بیتی مستقلی تخصیص می‌دهند تا مسیرهای هم‌نشین یک نشست از nonce مشترک استفاده نکنند؛ `with_tx_ctr` تنها ۴۰ بیت پایین شمارنده بسته را بازنویسی می‌کند و هنگام اتمام آن، `mpath_link::Error::NonceExhausted` را برمی‌گرداند.
- قابلیت `send_many` و ارسال دسته‌ای Linux GSO را از لینک زیرین به‌صورت شفاف عبور می‌دهد.

## جزئیات ارزیابی عملکرد

${ ./bench/detail.md }
