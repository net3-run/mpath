# Codificació i decodificació binària lleugera

`mpath-codec` proporciona primitives de codificació i decodificació escrites a mà en big-endian per als protocols de transport: enters de longitud fixa, enters de longitud variable LEB128 canònics, enters de longitud variable amb prefixo de dos bits QUIC (RFC 9000) i un `Reader` que permet taques sense còpia.

Mitjançant els trets `Encode` / `Decode` s'integren tipus personalitzats, sense dependre de cap marc de serialització ni assignar cap bufer intermedi.

## Ús i interfície

```rust
//! Demostració de codificació/decodificació d'ida i tornada amb Writer/Reader i enters de longitud variable QUIC.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Escriu un enter de longitud variable LEB128 canònic i una cadena
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Llegeix de nou del mateix bufer sense còpia
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // Enter de longitud variable amb prefixo de dos bits QUIC (RFC 9000)
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` i `Decode`

`Encode::encode(&self, w: &mut Writer)` escriu al bufer del cridant; `Decode::decode(&mut Reader)` llegeix d'una taca.

Ja està implementat per a enters de longitud fixa, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` i parelles. Les cadenes de bytes i les cadenes van precedides d'una longitud LEB128; `Option` es marca amb `0` / `1`; els enters sempre són big-endian.

`decode_exact` decodifica la taca sencera i rebutja els bytes sobrants. Amb el tret `bytes` habilitat, s'afegeix suport per a `Bytes`.

### `Writer` i `Reader`

`Writer::new(&mut [u8])` escriu a un bufer de mida fixa; si s'excedeix el límit, retorna `BufferFull`. `position` / `rewind` serveixen per omplir o reescriure, i `fill_u32_be` permet completar la longitud en una posició reservada. `finish` retorna la taca escrita.

`Reader::new(&[u8])` llegeix sense còpia. `take(n)` retorna una taca prestada, `take_rest` agafa la resta, `array::<N>()` copia un array de longitud fixa i `skip` avança. `position` / `remaining` / `is_empty` serveixen per comprovar els límits.

### Enters de longitud variable

`varint::encoded_len` calcula el nombre de bytes LEB128; `Writer::varint` i `Reader::varint` escriuen i llegeixen, i la decodificació rebutja codificacions no mínimes.

`varint::encode_quic` / `decode_quic` gestionen el format de prefixo de longitud de dos bits de la RFC 9000; `quic_len` retorna el nombre de bytes necessaris (1, 2, 4 o 8) i `QUIC_MAX` és el valor màxim.

### Funcions auxiliars

- `encode_vec` / `decode_vec`: codificació i decodificació de vectors amb prefixo sense límit de quantitat; la capacitat de decodificació està condicionada pels bytes restants.
- `encode_slice` / `decode_vec_bounded`: per a escenaris que requereixen un límit explícit; la decodificació està condicionada alhora per `max_len` i pels bytes restants.
- `encode_to_vec`: escriu a un bufer novament assignat i es duplica automàticament en trobar `BufferFull`.
- `encode_u32_framed`: escriu `[longitud u32_be | càrrega]` d'una sola vegada.
- `encode_vec_uninit`: escriu directament sobre la capacitat no inicialitzada, evitant la posada a zero.
