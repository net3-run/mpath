# Lettvekts binær koding/avkoding

`mpath-codec` gir overføringsprotokoller håndskrevne big-endian kodings-/avkodingsprimitiver: faste integer, kanoniske LEB128 variable-tyllde integer, RFC 9000 QUIC to-bit-forordede variable-tyllde integer, samt en `Reader` med null-kopieringsuttrekk.

Egentyper kobles til via `Encode` / `Decode`-trekk uten avhengighet av serieringsrammer og uten midlertidige bufringer.

## Bruk og grensesnitt

```rust
//! Demo av Writer/Reader koding/avkoding rundevei og QUIC variable-tyllde integer.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Skriv kanonisk LEB128 variable-tylld integer og streng
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Les tilbake fra samme buffer med null-kopiering
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC to-bit-forordet variable-tylld integer
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` og `Decode`

`Encode::encode(&self, w: &mut Writer)` skriver til kallerens buffer; `Decode::decode(&mut Reader)` leser fra uttrekk.

Implementert for faste integer, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` og tupler. Bytestreng og streng har LEB128-lengde som forord; `Option` markeres med `0` / `1`; integer er alltid big-endian.

`decode_exact` dekode et helt uttrekk og forkaster etterfølgende byte. Med `bytes`-trekk aktivt støttes `Bytes` i tillegg.

### `Writer` og `Reader`

`Writer::new(&mut [u8])` skriver fra fast buffer; ved overskjemming returneres `BufferFull`. `position` / `rewind` brukes til å fylle tilbake eller omskrive, `fill_u32_be` kan skrive lengde i forbeholdt posisjon. `finish` returnerer det skrevne uttrekk.

`Reader::new(&[u8])` leser med null-kopiering. `take(n)` returnerer lånt uttrekk, `take_rest` henter resten, `array::<N>()` kopierer fastarray, `skip` hopper frem. `position` / `remaining` / `is_empty` brukes til grensekontroll.

### Variable-tyllde integer

`varint::encoded_len` beregner antall LEB128-bytte; `Writer::varint` og `Reader::varint` skriver/leser, avkoding forkaster ikke-minste koding.

`varint::encode_quic` / `decode_quic` håndterer RFC 9000s to-bit lengde-forordformat, `quic_len` returnerer antall nødvendige byte (1, 2, 4 eller 8), `QUIC_MAX` er maksimumsverdien.

### Hjelpefunksjoner

- `encode_vec` / `decode_vec`: Koding/avkoding av forordede vektorer uten antallsbegrensning; avkodingskapasitet begrenses av gjenværende byte.
- `encode_slice` / `decode_vec_bounded`: For scener som krever eksplisitt øvre grense, begrenses avkoding samtidig av `max_len` og gjenværende byte.
- `encode_to_vec`: Skriver til nyallokert buffer, fordobles automatisk ved `BufferFull`.
- `encode_u32_framed`: Skriver `[u32_be lengde | last]` i ett trekk.
- `encode_vec_uninit`: Skriver direkte i ikke-initialisert kapasitet og unngår nullstillinger.
