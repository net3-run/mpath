# Leĝera binara kod-/dekodado

`mpath-codec` provas por transdaj protocoloj manfaritajn grandendecajn kod-/dekodajn primumojn: fiksalongajn entjerojn, normajn LEB128 variablo-longajn entjerojn, RFC 9000 QUIC du-bitan antaŭsufikan variablo-longan entieron, kaj `Reader` kun nula-kopia folioj.

Per `Encode` / `Decode` trajtoj propraj tipoj estas enligitaj, sen dependo de serializadaj frameworkoj kaj sen asigno de intermediataj buferoj.

## Uzado kaj interfacoj

```rust
//! Montras rondvojan kod-/dekodadon de Writer/Reader kaj QUIC variablo-longajn entjerojn.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Skribas norman LEB128 variablo-longan entieron kaj ŝnuron
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Legas reen per nula kopio el la sama bufero
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC du-bita antaŭsufika variablo-longa entjero
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` kaj `Decode`

`Encode::encode(&self, w: &mut Writer)` skribas en la vokintan buferon; `Decode::decode(&mut Reader)` legas el folio.

Jare faritaj por fiksalongaj entjeroj, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` kaj duopoj. Bajtoj kaj ŝnuroj havas antaŭmetitan LEB128 longon; `Option` estas markata per `0` / `1`; entjeroj ĉiam en grandendeca ordo.

`decode_exact` dekodas tutan folion kaj rifuzas postajn bajtojn. Post aktivigo de la `bytes` trajto, `Bytes` estas apogita kiel aldono.

### `Writer` kaj `Reader`

`Writer::new(&mut [u8])` skribas el fiksa bufero; elborda rendimanto donas `BufferFull`; `position` / `rewind` servas por repleno aŭ reskribo, `fill_u32_be` povas pliskribi longon en rezervita pozicio. `finish` rendimentas la skribitan folion.

`Reader::new(&[u8])` legas per nula kopio. `take(n)` rendimentas pruntitan folion, `take_rest` prenas la reston, `array::<N>()` kopias fiksalongan arayeon, `skip` antaŭpuŝas. `position` / `remaining` / `is_empty` servas por limojuĝoj.

### Variablo-longaj entjeroj

`varint::encoded_len` kalkulas la LEB128 bajtnombron; `Writer::varint` kaj `Reader::varint` skribas kaj legas; dekodado rifuzas ne-minimuman kodigitaĵon.

`varint::encode_quic` / `decode_quic` traktas la RFC 9000 du-bitan longan antaŭsufikan formaton; `quic_len` rendimentas la bezonatan bajtnombron (1, 2, 4 aŭ 8); `QUIC_MAX` estas la maksimuma valoro.

### Helpaj funkcioj

- `encode_vec` / `decode_vec`: kod-/dekodado de antaŭsufikitaj vektoroj sen kantolimo; la dekodebla kapacito estas limitata per restaj bajtoj.
- `encode_slice` / `decode_vec_bounded`: scenoj, kie eksplicita limo estas bezonata; dekodado estas samtempe limitata de `max_len` kaj restaj bajtoj.
- `encode_to_vec`: skribas en novan asignitan buferon; renkontante `BufferFull`, aŭtomate duplikas.
- `encode_u32_framed`: skribas en unu paŝo `[u32_be longo | ŝarĝo]`.
- `encode_vec_uninit`: skribas rekte sur neinitigita kapacio, evitante nuligon.
