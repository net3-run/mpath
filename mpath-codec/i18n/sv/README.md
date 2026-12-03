# Lättvikts binär kodning/avkodning

`mpath-codec` tillhandahåller handskrivna stortalsordnings kodnings-/avkodningsurval för transportprotokoll: fastlängdsheltalet, standardiserad LEB128 variabelheltal, RFC 9000 QUIC tvåbits prefiksd variabelheltal samt en `Reader` som stödjer nollkopia-slicing.

Anslut egna typer via `Encode` / `Decode`-traits utan beroende av serialiseringsramar och utan att tilldela mellangränsar.

## Användning och gränssnitt

```rust
//! Demonstrerar Writer/Reader retur-kodning/avkodning och QUIC variabelheltalet.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Skriv standardiserad LEB128 variabelheltal och sträng
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Läs tillbaka med nollkopia från samma buffert
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC tvåbits prefiksd variabelheltal
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` och `Decode`

`Encode::encode(&self, w: &mut Writer)` skriver till anroparens buffert; `Decode::decode(&mut Reader)` läser från en slicing.

Implementerat för fastlängdsheltalet, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` och tupler. Bytesträngar och strängar har LEB128-längd inledd; `Option` markeras med `0` / `1`; alla heltal är i stortalsordning.

`decode_exact` avkodar hela slicingen och avvisar efterföljande byte. Med `bytes`-faktan aktiverat stöds även `Bytes`.

### `Writer` och `Reader`

`Writer::new(&mut [u8])` skriver till en fast buffert, vid gränsöverskridning returneras `BufferFull`; `position` / `rewind` används för att skriva tillbaka eller omskriva, `fill_u32_be` kan komplettera längd på reserverad plats. `finish` returnerar den skrivna slicingen.

`Reader::new(&[u8])` läser med nollkopia. `take(n)` returnerar en lånad slicing, `take_rest` tar resten, `array::<N>()` kopierar en fastlängdsharray, `skip` flyttar fram. `position` / `remaining` / `is_empty` används för gränskontroll.

### Variabelheltalet

`varint::encoded_len` beräknar antalet LEB128-byte; `Writer::varint` och `Reader::varint` skriver respektive läser, avkodning avvisar icke-minsta kodning.

`varint::encode_quic` / `decode_quic` hanterar RFC 9000:s tvåbits längdprefiksfomat, `quic_len` returnerar det krävda antalet byte (1, 2, 4 eller 8), `QUIC_MAX` är maxvärdet.

### Hjälpfunktioner

- `encode_vec` / `decode_vec`: kodning/avkodning av prefixerade vektorer utan storhetsgräns; avkodningskapaciteten begränsas av återstående byte.
- `encode_slice` / `decode_vec_bounded`: scenarier där en explicit gräns krävs, avkodning begränsas samtidigt av `max_len` och återstående byte.
- `encode_to_vec`: skriver till nytilldelad buffert, vid `BufferFull` fördubblas automatiskt.
- `encode_u32_framed`: skriver på en gång som `[u32_be längd | last]`.
- `encode_vec_uninit`: skriver direkt på oinitierad kapacitet, undviker nollställning.
