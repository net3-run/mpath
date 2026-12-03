# Lahek binarni kodek

`mpath-codec` zagotavlja ročno napisane velikevrstne kodirne in dekodirne primitive za prenosne protokole: celoštevilske z fiksno dolžino, kanonične LEB128 celoštevilske spremenljive dolžine, celoštevilske spremenljive dolžine z dvobitno predpono po RFC 9000 QUIC ter `Reader` s podporo za rezanje brez kopiranja.

Z lastnostmi `Encode` / `Decode` se povežejo prilagojeni tipi, brez odvisnosti od serializacijskih okvirjev in brez alokacije vmesnih odsevnikov.

## Uporaba in vmesnik

```rust
//! Demonstrira krožno kodiranje in dekodiranje Writer/Reader ter QUIC celoštevilske spremenljive dolžine.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Zapiše kanonično LEB128 celoštevilko spremenljive dolžine in niz
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Prebere nazaj iz istega odsevnika brez kopiranja
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC celoštevilka spremenljive dolžine z dvobitno predpono
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` in `Decode`

`Encode::encode(&self, w: &mut Writer)` zapiše v odsevnik kličočega; `Decode::decode(&mut Reader)` prebere iz rezina.

Implementirano za celoštevilske z fiksno dolžino, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` in parni. Bajtni nizi in nizi so predponani z LEB128 dolžino; `Option` je označen s `0` / `1`; cele številke so vedno v velikem vrstnem redu.

`decode_exact` dekodira celotno rezino in zavrže slednje byte. Z omogočeno lastnostjo `bytes` dodatno podpira `Bytes`.

### `Writer` in `Reader`

`Writer::new(&mut [u8])` piše iz fiksnega odsevnika, izven mej vrne `BufferFull`; `position` / `rewind` za dopolnjevanje ali prepisovanje, `fill_u32_be` dopolni dolžino na rezerviranem položaju. `finish` vrne zapisano rezino.

`Reader::new(&[u8])` bere brez kopiranja. `take(n)` vrne posojeno rezino, `take_rest` vzame preostanek, `array::<N>()` kopira polje fiksne dolžine, `skip` napreduje. `position` / `remaining` / `is_empty` za preverjanje mej.

### Celoštevilske spremenljive dolžine

`varint::encoded_len` izračuna število bajtov LEB128; `Writer::varint` in `Reader::varint` pišeta in bereta, dekodiranje zavrne kodiranje, ki ni najkrajše.

`varint::encode_quic` / `decode_quic` obdelujeta dvobitni predponni format dolžine po RFC 9000, `quic_len` vrne zahtevano število bajtov (1, 2, 4 ali 8), `QUIC_MAX` je največja vrednost.

### Pomožne funkcije

- `encode_vec` / `decode_vec`: kodiranje in dekodiranje vektorja s predpono brez omejitve števila; zmogost dekodiranja je omejena s preostalimi bajti.
- `encode_slice` / `decode_vec_bounded`: scenariji z izrecno zgornjo mejo, dekodiranje je hkrati omejeno s `max_len` in preostalimi bajti.
- `encode_to_vec`: piše v novo dodeljen odsevnik, ob `BufferFull` samodejno podvoji.
- `encode_u32_framed`: enkratno zapiše `[u32_be dolžina | obremenitev]`.
- `encode_vec_uninit`: piše neposredno na nedoločeno zmogost, s čimer se izogne ničlni inicializaciji.
