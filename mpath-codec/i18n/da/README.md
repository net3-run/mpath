# Let binær koding/dekoding

`mpath-codec` leverer håndskrevne big-endian koding/dekoding-primitiver til transportprotokollen: fastlængde-integer, kanoniske LEB128 variabel-længde-integer, RFC 9000 QUIC to-bit-længdeprefix-variabel-længde-integer samt en `Reader` der understøtter null-copy-slicing.

Brugerdefinerede typer tilsluttes via `Encode` / `Decode`-traits, uden afhængighed af serialiseringsrammer og uden allokering af mellembuffere.

## Brug og grænseflade

```rust
//! Demonstrerer Writer/Reader koding/dekoding-rundtur og QUIC variabel-længde-integer.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Skriv kanonisk LEB128 variabel-længde-integer og streng
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Læs null-copy tilbage fra samme buffer
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC to-bit-længdeprefix-variabel-længde-integer
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` og `Decode`

`Encode::encode(&self, w: &mut Writer)` skriver til kalderens buffer; `Decode::decode(&mut Reader)` læser fra en slice.

Implementeret for fastlængde-integer, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` og tuples. Byte-strings og strenge har LEB128-længde foran; `Option` markeres med `0` / `1`; integer er altid big-endian.

`decode_exact` dekoder hele slice og afviser efterfølgende bytes. Med `bytes`-feature aktiveret understøttes derudover `Bytes`.

### `Writer` og `Reader`

`Writer::new(&mut [u8])` skriver fra en fast buffer og returnerer `BufferFull` ved overskridelse; `position` / `rewind` bruges til at skrive tilbage eller omskrive, `fill_u32_be` kan efterfylde længde på reserverede positioner. `finish` returnerer den skrevne slice.

`Reader::new(&[u8])` læser null-copy. `take(n)` returnerer en lånt slice, `take_rest` henter resten, `array::<N>()` kopierer en fastlængde-array, `skip` skubber fremad. `position` / `remaining` / `is_empty` bruges til grænsekontroller.

### Variabel-længde-integer

`varint::encoded_len` beregner antallet af LEB128-bytes; `Writer::varint` og `Reader::varint` skriver/læser; dekoding afviser ikke-minimale kodinger.

`varint::encode_quic` / `decode_quic` håndterer RFC 9000's to-bit-længdeprefix-format, `quic_len` returnerer nødvendigt antallet af bytes (1, 2, 4 eller 8), `QUIC_MAX` er den maksimale værdi.

### Hjælpefunktioner

- `encode_vec` / `decode_vec`: prefix-baseret vektor-koding/dekoding uden grænse for antal elementer; dekodningskapacitet begrænset af resterende bytes.
- `encode_slice` / `decode_vec_bounded`: til scenarier der kræver eksplicit øvre grænse; dekoding begrænset af både `max_len` og resterende bytes.
- `encode_to_vec`: skriver til ny allokeret buffer, dubler automatisk ved `BufferFull`.
- `encode_u32_framed`: skriver `[u32_be længde | payload]` i én gang.
- `encode_vec_uninit`: skriver direkte på uinitialiseret kapacitet og undgår nulstilling.
