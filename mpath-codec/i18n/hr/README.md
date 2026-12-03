# Lagani binarni codec

`mpath-codec` pruža ručno napisane big-endian primitive za kodiranje i dekodiranje protokola prijenosa: cijeli brojevi fiksne dužine, kanonski LEB128 varijabilni cijeli brojevi, RFC 9000 QUIC varijabilni cijeli brojevi s dvobitnim prefiksom te `Reader` s rezovima bez kopiranja.

Povezivanje prilagođenih tipova kroz `Encode` / `Decode` traitove, bez ovisnosti o okvirima za serializaciju i bez dodjele međubufra.

## Korištenje i sučelja

```rust
//! Demonstracija cikličkog kodiranja i dekodiranja s Writer/Reader i QUIC varijabilnih cijelih brojeva.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Zapisivanje kanonskog LEB128 varijabilnog cijelog broja i niza znakova
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Čitanje natrag iz istog međubufra bez kopiranja
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC varijabilni cijeli brojevi s dvobitnim prefiksom
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` i `Decode`

`Encode::encode(&self, w: &mut Writer)` zapisuje u međubufar pozivatelja; `Decode::decode(&mut Reader)` čita iz reza.

Implementirano za cijele brojeve fiksne dužine, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` i dvojke. Nizovima bajtova i nizovima znakova prethodi LEB128 dužina; `Option` označen je s `0` / `1`; cijeli brojevi uvijek su u big-endian poretku.

`decode_exact` dekodira cijeli rez i odbacuje preostale bajtove. Nakon omogućivanja značajke `bytes` dodatno se podržava `Bytes`.

### `Writer` i `Reader`

`Writer::new(&mut [u8])` zapisuje iz fiksnog međubufra, izlazak iz granica vraća `BufferFull`; `position` / `rewind` služe za dopunu ili prepisivanje, `fill_u32_be` dopisuje dužinu na rezerviranu poziciju. `finish` vraća zapisani rez.

`Reader::new(&[u8])` čita bez kopiranja. `take(n)` vraća posuđeni rez, `take_rest` uzima preostali dio, `array::<N>()` kopira polje fiksne dužine, `skip` napreduje. `position` / `remaining` / `is_empty` služe za provjeru granica.

### Varijabili cijeli brojevi

`varint::encoded_len` izračunava broj bajtova LEB128; `Writer::varint` i `Reader::varint` zapisuju i čitaju, dekodiranje odbacuje nekanonska kodiranja.

`varint::encode_quic` / `decode_quic` obrađuje RFC 9000 format s dvobitnim prefiksom dužine, `quic_len` vraća broj potrebnih bajtova (1, 2, 4 ili 8), `QUIC_MAX` je najveća vrijednost.

### Pomoćne funkcije

- `encode_vec` / `decode_vec`: kodiranje i dekodiranje vektora s prefiksom bez gornje granice broja elemenata; kapacitet dekodiranja ograničen preostalim bajtovima.
- `encode_slice` / `decode_vec_bounded`: scenariji koji zahtijevaju eksplicitnu gornju granicu, dekodiranje ograničeno i `max_len` i preostalim bajtovima.
- `encode_to_vec`: zapisuje u novo dodijeljeni međubufar, kod `BufferFull` automatski udvostručuje kapacitet.
- `encode_u32_framed`: u jednom potezu zapisuje `[u32_be dužina | opterećenje]`.
- `encode_vec_uninit`: izravno zapisuje u neinicijalizirani kapacitet, izbjegavajući poništavanje.
