# Yumşaq binar kodlaşdırma

`mpath-codec` ötürmə protokoluna əl ilə yazılmış böyük uclu (big-endian) kodlaşdırma/dekodlaşdırma primsivləri təqdim edir: sabit uzunluqlu tam ədədlər, standart LEB128 dəyişən uzunluqlu tam ədədlər, RFC 9000 QUIC iki bitlik prefix dəyişən uzunluqlu tam ədədlər və sıfır kopyalama ilə dilimləyən `Reader`.

Məxsusi tipləri `Encode` / `Decode` traitləri vasitəsilə qoşmaq mümkündür; seriallaşdırma çərçivəsindən asılı deyil, ara bufer də əyrilmir.

## İstifadə və interfeys

```rust
//! Writer/Reader irəli-geri kodlaşdırma və QUIC dəyişən uzunluqlu tam ədədlərin nümayişi.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Standart LEB128 dəyişən uzunluqlu tam ədəd və qeyd yazmaq
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Eyni buferdən sıfır kopyalama ilə geri oxumaq
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC iki bitlik prefix dəyişən uzunluqlu tam ədədlər
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` və `Decode`

`Encode::encode(&self, w: &mut Writer)` çağıran tərəfin buferinə yazır; `Decode::decode(&mut Reader)` dilimdən oxuyur.

Sabit uzunluqlu tam ədədlər, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` və cüt (tərpaz) üçün həyata keçirilib. Bayt dizilimləri və qeydlər üçün əvvəllə LEB128 uzunluğu yerləşdirilir; `Option` `0` / `1` ilə işarələnir; bütün tam ədədlər böyük uclu tərzindədir.

`decode_exact` bütün dilimi dekodlaşdırır və ardınca qalan baytları rədd edir. `bytes` xüsusiyyəti aktivləşdirildikdə əlavə olaraq `Bytes` dəstəklənir.

### `Writer` və `Reader`

`Writer::new(&mut [u8])` sabit buferə yazır, sərhəddən keçəndə `BufferFull` qaytarır; `position` / `rewind` geri yazma və ya yenidən yazma üçün istifadə olunur, `fill_u32_be` ehtiyat yerində uzunluğu tamamlamaqla yazı bilər. `finish` yazılmış dilimi qaytarır.

`Reader::new(&[u8])` sıfır kopyalama ilə oxuyur. `take(n)` ödənmiş dilimi qaytarır, `take_rest` qalan hissəni götürür, `array::<N>()` sabit uzunluqlu massiv kopyalayır, `skip` irəliləyir. `position` / `remaining` / `is_empty` sərhəd müəyyənləşdirmək üçün istifadə olunur.

### Dəyişən uzunluqlu tam ədədlər

`varint::encoded_len` LEB128 bayt sayını hesablayır; `Writer::varint` və `Reader::varint` yazma/oxuma işinə baxır, dekodlaşdırma qısa olmayan kodlamaları rədd edir.

`varint::encode_quic` / `decode_quic` RFC 9000-dəki iki bitlik uzunluq prefix formatını işləyir, `quic_len` tələb olunan bayt sayını qaytarır (1, 2, 4 və ya 8), `QUIC_MAX` maksimal dəyərdır.

### Köməkçi funksiyalar

- `encode_vec` / `decode_vec`: miqdar limiti olmayan prefix ilə vektor kodlaşdırma/dekodlaşdırması; dekodlaşdırma tutumu qalan baytlarla məhdudlaşdırılır.
- `encode_slice` / `decode_vec_bounded`: açıq yuxarı limit tələb edən hallar, dekodlaşdırma həm `max_len`, həm də qalan baytlarla məhdudlaşdırılır.
- `encode_to_vec`: yeni ayrılan buferə yazır, `BufferFull`-ə rast gəldikdə avtomatik iki qat artır.
- `encode_u32_framed`: bir dəfəyə `[u32_be uzunluq | yükləmə]` şəklində yazır.
- `encode_vec_uninit`: birbaşa təsdiq olunmamış tutuma yazır, sıfırlamadan qaçınır.
