# Hafif İkili Kodlama/Çözme

`mpath-codec`, taşıma protokolü için elle yazılmış büyük uçtan kodlama/çözme primitifleri sağlar: sabit uzunluklu tamsayılar, standart LEB128 değişken uzunluklu tamsayılar, RFC 9000 QUIC iki bit önekli değişken uzunluklu tamsayılar ve sıfır kopya dilimlemeye izin veren `Reader`.

Özel tipler `Encode` / `Decode` trait'leri üzerinden entegre edilir; serileştirme çerçevesine bağımlılık yoktur ve ara tampon tahsisi yapılmaz.

## Kullanım ve Arayüz

```rust
//! Writer/Reader gidip gelme kodlama/çözme ve QUIC değişken uzunluklu tamsayılarını gösterir.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Standart LEB128 değişken uzunluklu tamsayı ve dizeği yazar
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Aynı tampondan sıfır kopya ile geri okur
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC iki bit önekli değişken uzunluklu tamsayı
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` ve `Decode`

`Encode::encode(&self, w: &mut Writer)` çağıran tarafın tamponuna yazar; `Decode::decode(&mut Reader)` dilimden okur.

Sabit uzunluklu tamsayılar, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` ve ikili çiftler için uygulanmıştır. Bayt dizileri ve dizeler LEB128 uzunluk önekini taşır; `Option`, `0` / `1` etiketi kullanır; tamsayılar her zaman büyük uçtandır.

`decode_exact` tüm dilimi çözer ve sonda artan baytları reddeder. `bytes` özelliği etkinleştirildiğinde ek olarak `Bytes` desteklenir.

### `Writer` ve `Reader`

`Writer::new(&mut [u8])` sabit tampondan yazar, sınır aşımında `BufferFull` döndürür; `position` / `rewind` geriye doldurma veya yeniden yazma için, `fill_u32_be` ayrılmış konumlara uzunluk tamamlama için kullanılır. `finish` yazılan dilimi döndürür.

`Reader::new(&[u8])` sıfır kopya okuma yapar. `take(n)` ödünç dilim döndürür, `take_rest` kalan bölümü alır, `array::<N>()` sabit uzunluklu dizi kopyalar, `skip` ileri ilerletir. `position` / `remaining` / `is_empty` sınır kontrolü için kullanılır.

### Değişken Uzunluklu Tamsayılar

`varint::encoded_len` LEB128 bayt sayısını hesaplar; `Writer::varint` ve `Reader::varint` yazar/okur, çözme en kısa olmayan kodlamayı reddeder.

`varint::encode_quic` / `decode_quic`, RFC 9000 iki bit uzunluk önek formatını işler, `quic_len` gerekli bayt sayısını döndürür (1, 2, 4 veya 8), `QUIC_MAX` maksimum değerdir.

### Yardımcı Fonksiyonlar

- `encode_vec` / `decode_vec`: sayı sınırı olmayan önekli vektör kodlama/çözme; çözme kapasitesi kalan baytlarla sınırlıdır.
- `encode_slice` / `decode_vec_bounded`: açık üst sınır gerektiren senaryolar, çözme hem `max_len` hem de kalan baytlarla sınırlıdır.
- `encode_to_vec`: yeni tahsis edilen tampona yazar, `BufferFull` durumunda otomatik ikiye katlar.
- `encode_u32_framed`: tek seferde `[u32_be uzunluk | yük]` yazar.
- `encode_vec_uninit`: doğrudan başlatılmamış kapasiteye yazar, sıfırlamadan kaçınır.
