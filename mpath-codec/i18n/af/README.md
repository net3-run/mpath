# Ligte binêre enkodeer/dekoder

`mpath-codec` bied handgeskrewe groot-eind kodeerprimitiewe vir oordragprotokolle: vaste-lengte-heelgetalle, kanonieke LEB128 veranderbare-lengte-heelgetalle, RFC 9000 QUIC twee-bit-voorvoegsel-veranderbare-lengte-heelgetalle, en 'n `Reader` met nul-kopie-snystukke.

Sluit aan by aangepaste tipes deur die `Encode` / `Decode`-trekke; sonder afhanklikheid van 'n serialiseringsraamwerk en sonder tussenliggende buffertoewysing.

## Gebruik en koppelvlak

```rust
//! Demonstreer Writer/Reader rondom-enkodeer/dekodeer en QUIC veranderbare-lengte-heelgetalle.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Skryf 'n kanonieke LEB128 veranderbare-lengte-heelgetal en 'n string
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Lees met nul-kopie terug vanaf dieselfde buffer
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC twee-bit-voorvoegsel-veranderbare-lengte-heelgetalle
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` en `Decode`

`Encode::encode(&self, w: &mut Writer)` skryf na die roepers buffer; `Decode::decode(&mut Reader)` lees vanaf 'n snystuk.

Geïmplementeer vir vaste-lengte-heelgetalle, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` en tuppels. Byte-strings en strings word met 'n LEB128-lengte-voorvoegsel gemerk; `Option` word met `0` / `1` gemerk; heelgetalle is altyd groot-eind.

`decode_exact` dekodeer die volledige snystuk en weier aanhangende bytes. Met die `bytes`-eenskap ingeskakel word `Bytes` addisioneel ondersteun.

### `Writer` en `Reader`

`Writer::new(&mut [u8])` skryf vanaf 'n vaste buffer; grensoorskryding gee `BufferFull` terug; `position` / `rewind` vir terugvul of herskryf; `fill_u32_be` vul lengte in 'n gereserveerde posisie. `finish` gee die geskrewe snystuk terug.

`Reader::new(&[u8])` lees met nul-kopie. `take(n)` gee 'n geleende snystuk terug; `take_rest` neem die res; `array::<N>()` kopieer 'n vaste-lengte-array; `skip` beweeg vorentoe. `position` / `remaining` / `is_empty` vir grensbeoordeling.

### Veranderbare-lengte-heelgetalle

`varint::encoded_len` bereken die LEB128-byte-aantal; `Writer::varint` en `Reader::varint` skryf en lees; dekodering weier nie-minimale kodeering.

`varint::encode_quic` / `decode_quic` hanteer die RFC 9000 twee-bit-lengte-voorvoegselformaat; `quic_len` gee die vereiste byte-aantal (1, 2, 4 of 8) terug; `QUIC_MAX` is die maksimumwaarde.

### Hulpprofies

- `encode_vec` / `decode_vec`: voorvoegsel-kodeering/dekodering sonder kapping; dekoderingskapasiteit word deur resensie bytes beperk.
- `encode_slice` / `decode_vec_bounded`: vir scenario's wat 'n eksplisiete maksimum benodig; dekodering word gelyktyds deur `max_len` en resensie bytes beperk.
- `encode_to_vec`: skryf na 'n nuut toegewyse buffer; by `BufferFull` word outomaties verdubbel.
- `encode_u32_framed`: skryf in een keer `[u32_be lengte | las]`.
- `encode_vec_uninit`: skryf direk op ongeïnisialiseerde kapasiteit, vermy nulling.
