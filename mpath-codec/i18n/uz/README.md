# Yengil ikkinarli kodlash-dekodlash

`mpath-codec` uzlashma protokollar uchun qo'lda yozilgan katta bit tartibidagi kodlash-dekodlash primitivlarini taqdim etadi: aniq uzunlikdagi butun sonlar, normallashtirilgan LEB128 o'zgaruvchan uzunlikdagi butun sonlar, RFC 9000 QUIC ikki bit prefiksli o'zgaruvchan uzunlikdagi butun sonlar hamda nusxasiz bo'lisha olish imkonini beruvchi `Reader`.

`Encode` / `Decode` traitlari orqali maxsus turlarni ulash; seriyalashlash karkaslaridan mustaqil, o'rtacha bufer ajratilmaydi.

## Ishlatish va interfeys

```rust
//! Writer/Reader orqali borib-qaytish kodlash-dekodlashi va QUIC o'zgaruvchan uzunlikdagi butun sonlarni namoyish qilish.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Normallashtirilgan LEB128 o'zgaruvchan uzunlikdagi butun son va matnni yozish
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Xuddi shu buferdan nusxasiz o'qib olish
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC ikki bit prefiksli o'zgaruvchan uzunlikdagi butun sonlar
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` va `Decode`

`Encode::encode(&self, w: &mut Writer)` chaqiruvchi buferiga yozadi; `Decode::decode(&mut Reader)` tadan o'qiydi.

Aniq uzunlikdagi butun sonlar, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` va ikkilik uchun amalga oshirilgan. Baytlar va matnlar oldiga LEB128 uzunlik qo'yiladi; `Option` `0` / `1` belgisi bilan; butun sonlar doim katta bit tartibida.

`decode_exact` butun tadani dekodlaydi va ortiqcha baytlarni rad etadi. `bytes` xususiyati yoqilgach, qo'shimcha `Bytes` qo'llab-quvvatlanadi.

### `Writer` va `Reader`

`Writer::new(&mut [u8])` aniq buferdan yozadi, chegaradan chiqqanda `BufferFull` qaytaradi; `position` / `rewind` qayta to'ldirish yoki qayta yozish uchun, `fill_u32_be` ajratilgan joyda uzunlikni to'ldirish mumkin. `finish` yozilgan tadani qaytaradi.

`Reader::new(&[u8])` nusxasiz o'qish. `take(n)` bo'g'langan tadani qaytaradi, `take_rest` qolgan qismni oladi, `array::<N>()` aniq uzunlikdagi massivni nusxalaydi, `skip` oldinga suriladi. `position` / `remaining` / `is_empty` chegarani aniqlash uchun.

### O'zgaruvchan uzunlikdagi butun sonlar

`varint::encoded_len` LEB128 baytlar sonini hisoblaydi; `Writer::varint` va `Reader::varint` yozish-o'qish, dekodlash eng qisqa kodlashdan boshqasini rad etadi.

`varint::encode_quic` / `decode_quic` RFC 9000 ikki bit uzunlik prefiksi formatini qayta ishlaydi, `quic_len` kerakli baytlar sonini qaytaradi (1, 2, 4 yoki 8), `QUIC_MAX` maksimal qiymat.

### Yordamchi funksiyalar

- `encode_vec` / `decode_vec`: soni chegaralanmagan prefiksli vektor kodlash-dekodlashi; dekodlash sig'imi qolgan baytlar bilan cheklanadi.
- `encode_slice` / `decode_vec_bounded`: aniq yuqori chegara talab qilinadigan holatlar, dekodlash bir vaqtda `max_len` va qolgan baytlar bilan cheklanadi.
- `encode_to_vec`: yangi ajratilgan buferga yozadi, `BufferFull` uchraganda avtomatik ikki barobar oshiradi.
- `encode_u32_framed`: bir zarbada `[u32_be uzunlik | yuk]` yozadi.
- `encode_vec_uninit`: to'ldirilmagan sig'imga bevosita yozadi, nolga to'ldirishdan qochadi.
