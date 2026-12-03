# Lichtgewichtige binaire codering en decodering

`mpath-codec` biedt handgeschreven big-endian-coderings- en decoderingsprimitieven voor transportprotocollen: vaste-lengte-integers, canonieke LEB128-variabele-lengte-integers, RFC 9000 QUIC tweebits-prefix-variabele-lengte-integers, en een `Reader` met zero-copy-slice-ondersteuning.

Sluit aangepaste types aan via de `Encode` / `Decode`-traits, zonder afhankelijkheid van serialisatieframeworks en zonder tussenbuffers te alloceren.

## Gebruik en interfaces

```rust
//! Demostreert Writer/Reader round-trip-codering en -decodering en QUIC-variabele-lengte-integers.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Schrijf canonieke LEB128-variabele-lengte-integers en strings
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Lees met zero-copy terug uit dezelfde buffer
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC tweebits-prefix-variabele-lengte-integers
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` en `Decode`

`Encode::encode(&self, w: &mut Writer)` schrijft naar de buffer van de aanroeper; `Decode::decode(&mut Reader)` leest uit een slice.

Geïmplementeerd voor vaste-lengte-integers, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` en tuples. Byte-strings en tekststrings worden voorafgegaan door een LEB128-lengte; `Option` wordt gemarkeerd met `0` / `1`; integers zijn altijd big-endian.

`decode_exact` decodeert de volledige slice en wijst achtergebleven bytes af. Met de `bytes`-feature geactiveerd wordt additioneel `Bytes` ondersteund.

### `Writer` en `Reader`

`Writer::new(&mut [u8])` schrijft uit een vaste buffer; een overflow geeft `BufferFull` terug; `position` / `rewind` dienen voor backfill of overschrijven, `fill_u32_be` schrijft de lengte op een vooraf gereserveerde positie. `finish` geeft de geschreven slice terug.

`Reader::new(&[u8])` leest met zero-copy. `take(n)` geeft een geleende slice terug, `take_rest` haalt het restant op, `array::<N>()` kopieert een vaste-lengte-array, `skip` gaat vooruit. `position` / `remaining` / `is_empty` dienen voor randafhandeling.

### Variabele-lengte-integers

`varint::encoded_len` berekent het aantal LEB128-bytes; `Writer::varint` en `Reader::varint` schrijven en lezen, waarbij de decodering niet-kortste encoding weigert.

`varint::encode_quic` / `decode_quic` behandelen het RFC 9000-tweebits-lengteprefixformaat; `quic_len` geeft het benodigde aantal bytes terug (1, 2, 4 of 8); `QUIC_MAX` is de maximale waarde.

### Hulpfuncties

- `encode_vec` / `decode_vec`: prefix-gebaseerde vector-codering en -decodering zonder limiet op het aantal elementen; de decodeer-capaciteit is beperkt tot de resterende bytes.
- `encode_slice` / `decode_vec_bounded`: voor situaties die een expliciet maximum vereisen; de decodering is tegelijk beperkt door `max_len` en de resterende bytes.
- `encode_to_vec`: schrijft naar een nieuw gereserveerde buffer en vergroot deze automatisch bij `BufferFull`.
- `encode_u32_framed`: schrijft in één keer `[u32_be lengte | payload]`.
- `encode_vec_uninit`: schrijft direct in niet-geïnitialiseerde capaciteit, zonder opslag naar nul.
