# Lekkie kodowanie i dekodowanie danych binarnych

`mpath-codec` udostępnia ręcznie zaimplementowane prymitywy kodowania i dekodowania w porządku big-endian dla protokołów transportowych: liczby całkowite o stałej długości, kanoniczne liczby całkowite o zmiennej długości LEB128, liczby całkowite o zmiennej długości QUIC z dwubitowym prefiksem, zdefiniowane w RFC 9000, oraz `Reader` umożliwiający tworzenie wycinków bez kopiowania.

Własne typy można integrować za pomocą cech `Encode` / `Decode`, bez korzystania z frameworków serializacji i bez alokowania buforów pośrednich.

## Użycie i interfejs

```rust
//! Demonstracja pełnego cyklu kodowania i dekodowania przy użyciu Writer/Reader oraz liczb całkowitych o zmiennej długości QUIC.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Zapis kanonicznych liczb całkowitych o zmiennej długości LEB128 i ciągów znaków
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Odczyt z tego samego bufora bez kopiowania
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // Liczby całkowite o zmiennej długości QUIC z dwubitowym prefiksem, zgodne z RFC 9000
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` i `Decode`

`Encode::encode(&self, w: &mut Writer)` zapisuje do bufora dostarczonego przez kod wywołujący; `Decode::decode(&mut Reader)` odczytuje z wycinka.

Implementacje są dostępne dla liczb całkowitych o stałej długości, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` i krotek dwuelementowych. Ciągi bajtów i ciągi znaków poprzedza długość zakodowana w LEB128; dla `Option` znacznikiem jest `0` / `1`; wszystkie liczby całkowite używają porządku bajtów big-endian.

`decode_exact` dekoduje cały wycinek i odrzuca nadmiarowe bajty na końcu. Po włączeniu funkcjonalności `bytes` uzyskuje się dodatkową obsługę `Bytes`.

### `Writer` i `Reader`

`Writer::new(&mut [u8])` zapisuje do bufora o stałym rozmiarze, a przy braku miejsca zwraca `BufferFull`; `position` / `rewind` służą do uzupełniania wcześniejszych danych lub ponownego zapisu, a `fill_u32_be` pozwala uzupełnić długość w zarezerwowanym miejscu. `finish` zwraca wycinek zapisanych danych.

`Reader::new(&[u8])` odczytuje dane bez kopiowania. `take(n)` zwraca pożyczony wycinek, `take_rest` pobiera pozostałą część, `array::<N>()` kopiuje dane do tablicy o stałej długości, a `skip` przesuwa pozycję odczytu do przodu. `position` / `remaining` / `is_empty` służą do kontrolowania granic.

### Liczby całkowite o zmiennej długości

`varint::encoded_len` oblicza długość kodowania LEB128 w bajtach; `Writer::varint` i `Reader::varint` zapisują i odczytują wartości, a dekoder odrzuca kodowanie, które nie jest najkrótsze.

`varint::encode_quic` / `decode_quic` obsługują format z dwubitowym prefiksem długości zgodny z RFC 9000, `quic_len` zwraca wymaganą liczbę bajtów (1, 2, 4 lub 8), a `QUIC_MAX` określa wartość maksymalną.

### Funkcje pomocnicze

- `encode_vec` / `decode_vec`: kodowanie i dekodowanie wektorów z prefiksem, bez limitu liczby elementów; pojemność podczas dekodowania jest ograniczona liczbą pozostałych bajtów.
- `encode_slice` / `decode_vec_bounded`: do sytuacji wymagających jawnego limitu; dekodowanie jest jednocześnie ograniczone przez `max_len` i liczbę pozostałych bajtów.
- `encode_to_vec`: zapisuje do nowo alokowanego bufora i automatycznie podwaja jego rozmiar po wystąpieniu `BufferFull`.
- `encode_u32_framed`: zapisuje całość jednorazowo jako `[u32_be długość | ładunek]`.
- `encode_vec_uninit`: zapisuje bezpośrednio do niezainicjowanego, zarezerwowanego obszaru pamięci, unikając zerowania.
