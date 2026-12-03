# Lette binærkodek

`mpath-codec` tilgjere handskrive kodekprimitivar i stor endian for transportsprotkollar: fastlengd heiltal, normative LEB128-variabelheiltal, RFC 9000 QUIC to-bits-foregrep-variabelheiltal, og ein `Reader` med nullkopieringsskiving.

Gjennom `Encode` / `Decode`-trekkar kan ein kople inn eiga typar utan avhengigheit av serialiseringsrammar og utan å allokerer mellombufferar.

## Bruk og grensesnitt

```rust
//! Visar rundreise-koddekoding med Writer/Reader og QUIC-variabelheiltal.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Skriv normativt LEB128-variabelheiltal og streng
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Les attende frå same buffer med nullkopiering
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC to-bits-foregrep-variabelheiltal
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` og `Decode`

`Encode::encode(&self, w: &mut Writer)` skriv inn i bufferen til kallar; `Decode::decode(&mut Reader)` les frå ein oppting.

Implementert for fastlengd heiltal, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` og to-tuplar. Byteopptingar og strengar har LEB128-lengd som foregrep; `Option` merkt med `0` / `1`; heiltal er alltid i stor endian.

`decode_exact` dekode heile opptinga og avvisar etterfølgjande byte. Når `bytes`-egenskapen er aktivert, støttast òg `Bytes`.

### `Writer` og `Reader`

`Writer::new(&mut [u8])` skriv frå ein fast buffer; ved overskriving av grenser returnerast `BufferFull`; `position` / `rewind` til å skrive attende eller omskrive, `fill_u32_be` kan fylle inn lengd i reserverte posisjonar. `finish` returnerer den skrivne opptinga.

`Reader::new(&[u8])` les med nullkopiering. `take(n)` returnerer ein lånt oppting, `take_rest` tek resten, `array::<N>()` kopierer ein fastlengd-matrise, `skip` flyttar fram. `position` / `remaining` / `is_empty` for grensekontroll.

### Variabelheiltal

`varint::encoded_len` rekner ut LEB128-bytetall; `Writer::varint` og `Reader::varint` skriv og les, avkoding avviser ikkje-kortaste kodder.

`varint::encode_quic` / `decode_quic` handterer RFC 9000 to-bits lengdforegrep-format, `quic_len` returnerer naudsynte byte (1, 2, 4 eller 8), `QUIC_MAX` er maksimumsverdi.

### Hjelpsfunksjonar

- `encode_vec` / `decode_vec`: koding/avkoding av vektorar med lengd-foregrep utan elementtak; avkodingskapasitet er avgrensa av gjenværande byte.
- `encode_slice` / `decode_vec_bounded`: for situasjonar som krev eksplisitt tak; avkoding er avgrensa av både `max_len` og gjenværande byte.
- `encode_to_vec`: skriv til eit nyleg allokertert buffer, aukar automatisk dobbelt når `BufferFull` oppstår.
- `encode_u32_framed`: skriv på eitt slag `[u32_be lengd | last]`.
- `encode_vec_uninit`: skriv direkte i uinitiasert kapasitet, unngår nullstilling.
