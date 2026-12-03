# Codare/decodare binară ușoară

`mpath-codec` oferă primitive de codare/decodare big-endian scrise manual pentru protocoale de transfer: întregi de lungime fixă, întregi variabile LEB128 canonice, întregi variabile cu prefix de doi biți QUIC RFC 9000, precum și un `Reader` care permite felii zero-copy.

Tipurile personalizate se integrează prin trăsăturile `Encode` / `Decode`, fără dependențe de cadre de serializare și fără alocare de buffer intermediar.

## Utilizare și interfață

```rust
//! Demonstră codare/decodare round-trip Writer/Reader și întreguri variabile QUIC.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Scrie un întreg variabil LEB128 canonic și un șir de caractere
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Citește înapoi zero-copy din același buffer
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // Întreg variabil cu prefix de doi biți QUIC RFC 9000
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` și `Decode`

`Encode::encode(&self, w: &mut Writer)` scrie în bufferul apelantului; `Decode::decode(&mut Reader)` citește dintr-o felie.

Implementate pentru întregi de lungime fixă, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` și perechi. Șirurile de octeți și șirurile de caractere au lungimea LEB128 prefixată; `Option` este marcat cu `0` / `1`; întregurile sunt întotdeauna big-endian.

`decode_exact` decodifică întreaga felie și respinge octeții urmăși. Cu funcția `bytes` activată, se adaugă suport pentru `Bytes`.

### `Writer` și `Reader`

`Writer::new(&mut [u8])` scrie dintr-un buffer fix; depășirea limitei returnează `BufferFull`; `position` / `rewind` pentru rescriere sau reîncadrare, `fill_u32_be` permite completarea lungimii la o poziție rezervată. `finish` returnează felia scrisă.

`Reader::new(&[u8])` citește zero-copy. `take(n)` returnează o felie împrumutată, `take_rest` ia restul, `array::<N>()` copiază un array de lungime fixă, `skip` avansează. `position` / `remaining` / `is_empty` pentru verificarea limitelor.

### Întreguri variabile

`varint::encoded_len` calculează numărul de octeți LEB128; `Writer::varint` și `Reader::varint` scriu/citesc, iar decodificarea respinge codificările non-minimale.

`varint::encode_quic` / `decode_quic` gestionează formatul cu prefix de lungime de doi biți din RFC 9000, `quic_len` returnează numărul de octeți necesari (1, 2, 4 sau 8), `QUIC_MAX` este valoarea maximă.

### Funcții auxiliare

- `encode_vec` / `decode_vec`: codare/decodare a vectorilor cu prefix, fără limită de număr de elemente; capacitatea decodificării este limitată de octeții rămași.
- `encode_slice` / `decode_vec_bounded`: pentru scenarii care necesită o limită explicită; decodificarea este limitată simultan de `max_len` și de octeții rămași.
- `encode_to_vec`: scrie într-un buffer nou alocat; la întâlnirea cu `BufferFull` se dublează automat.
- `encode_u32_framed`: scrie într-o singură operație `[u32_be lungime | încărcare]`.
- `encode_vec_uninit`: scrie direct pe capacitatea neinitializată, evitând ștergerea cu zero.
