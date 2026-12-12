# `ihash` asosidagi paketlarni aralashlashtirish va demultiplexlash

`mpath-obfs` ko'p yo'nalishli uzatishlar uchun yengil oqim aralashlashtirishini, teg to'liqligini tekshirishni hamda umumiy portda `O(1)` sessiya yo'nalishini ta'minlaydi; [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) bilan birgalikda istalgan nol ko'chirishli asinkron kanalni bevosita qoplash mumkin.

Protokol ikkita qat'iy paket boshini taqdim etadi: `ihash` oqim aralashlashtirish rejimi 20 bayt (`wire_sid(8) | nonce(8) | tag(4)`), AEAD rejimi (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) esa 32 bayt (qo'shimcha 16 baytli autentifikatsiya tegi bilan); ikkalasi ham umumiy qat'iy portda `O(1)` sessiya demultiplexlashni qo'llab-quvvatlaydi.

## Ishlash samaradorligi taqqoslashi

${ ./bench/overview.md }

## Ishlatish va interfeys

```rust
//! `ObfsKey` orqali joyida paketlash, `O(1)` sessiya aniqlash va joyida paketni ochishni namoyish etish.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Ochiq matnni joyida aralashlashtirish va dastlabki 20 baytga aralashlash boshini hamda tekshiruv tegini yozish
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Umumiy port repeteri to'liq sessiya holatini saqlab turmasdan ham sessiya identifikatorini `O(1)` vaqtda ajratib oladi
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Tegni tekshirish va ochiq matn kesimini joyida tiklash
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

To'liq kodni [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs) da ko'ring.

### `ObfsKey` va ramka formati

- `ObfsKey::from_uuid(uuid)`: 16 baytli sessiya UUID'sidan sessiya yo'nalish ID'si, teg urug'i va tasodifiy son tuzilmasini hosil qiladi.
- `ObfsKey::peek_session_id(pkt)`: yuklamani deşifrlamasdan turib, 20 baytli paket boshidan `session_id()` ni qaytarib oladi.
- `seal_in_place` / `seal_into`: `ihash` rejimida yo'nalishni farqlaydigan nonce, XOR kalit oqimi va 32 bitli teg hosil qiladi; `ObfsMode` AEAD'ni yoqqanda qo'shimcha ravishda `seal_aead_in_place`, `seal_aead256_in_place` va `seal_aegis_in_place` funksiyalari ham taqdim etiladi.
- `open_in_place` / `open_shift`: sessiya ID'si va 32 bitli tegni tekshirib, aralashlangan ma'lumotni joyida deşifrlaydi.
- `open_in_place_table`: yuqoridagi tekshiruvlarga yo'nalish bitini va ko'p yuboruvchilar uchun takroriy uzatishlar jadvalini qo'shadi; xizmat ko'rsatuvchi tomonda bir sessiyaning ko'chma yo'llari uchun bitta jadvaldan foydalanishga mos keladi.

### `ObfsLink` kanal qoplami

[mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) ning `AsyncLink<B>` xususiyatini amalga oshiradi:

- Qabul va uzatish jarayonlari chaqiruvchi tomon qaytaradigan `OwnedBuf` ichida joyida bajariladi va tekshiriladi; qo'shimcha dastgoh buferi ajratilmaydi.
- `recv_meta_bytes` `BytesMut` ustida bevosita joyida paketni ochadi, GRO bo'linmalari esa bir xil qabul xotirasidan foydalanadi; `try_recv_mmsg` joyida tekshirishdan so'ng `RxMeta::head` va `buf_idx` orqali ma'lumotni ko'chirmasdan topshiradi.
- `new_aead`, `new_aead256`, `new_aead256_shared` va `new_aegis` orqali AES-128-GCM, umumiy aylanma kalitli yo'nalishli AES-256-GCM yoki AEGIS-128L'ni yoqish mumkin; ularga mos ravishda `open_aead_in_place`, `open_aead256_in_place` va `open_aegis_in_place` funksiyalari taqdim etiladi.
- Barcha konstruktoryorlar yo'nalish tekshiruvi va 2048 bitli sirpanma takroriy uzatishlar oynasini standart ravishda yoqadi; takroriy uzatishlar jadvali 8 ta sender'dan boshlab ehtiyojga qarab kengayib, xizmat ko'rsatuvchi tomonning ko'p yo'nalishli uzatmalari va teshik ochish tekshiruvlarining tarmoqlanishini qamrab oladi. Uni faqat yuqori qatlamda xuddi shunday tekshiruv bajarilgan taqdirdagina `without_replay_guard` orqali o'chirish mumkin.
- Barcha konstruktoryorlar `getrandom` orqali har bir kanal uchun mustaqil 23 bitli yuboruvchi ID'sini ajratadi, shu sababli bir sessiyaning birodar yo'llari bir xil nonce'dan foydalanmaydi; `with_tx_ctr` faqat pastki 40 bitli paket raqamini almashtiradi, u tugaganda esa `mpath_link::Error::NonceExhausted` qaytariladi.
- Quyi kanalning `send_many` va Linux GSO orqali ommaviy uzatish imkoniyatlarini bevosita uzatadi.

## Ishlash samaradorligi baholashining tafsilotlari

${ ./bench/detail.md }
