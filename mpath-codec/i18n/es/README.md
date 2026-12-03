# Codificación binaria liviana

`mpath-codec` ofrece primitivas de codificación y decodificación en big-endian escritas a mano para el protocolo de transporte: enteros de longitud fija, enteros de longitud variable LEB128 canónicos, enteros de longitud variable con prefijo de dos bits QUIC (RFC 9000) y un `Reader` que permite rebanar sin copia cero.

Se integra con tipos personalizados a través de los traits `Encode` / `Decode`, sin depender de un marco de serialización ni asignar buffers intermedios.

## Uso e interfaces

```rust
//! Demuestra el codificado/decodificado de ida y vuelta de Writer/Reader y los enteros de longitud variable QUIC.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Escribe un entero de longitud variable LEB128 canónico y una cadena
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Lee de vuelta del mismo buffer sin copia cero
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // Entero de longitud variable con prefijo de dos bits QUIC (RFC 9000)
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` y `Decode`

`Encode::encode(&self, w: &mut Writer)` escribe en el buffer del llamador; `Decode::decode(&mut Reader)` lee desde una rebanada.

Ya implementado para enteros de longitud fija, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` y pares. Las cadenas de bytes y las cadenas de caracteres van precedidas por la longitud LEB128; `Option` se marca con `0` / `1`; los enteros siempre en big-endian.

`decode_exact` decodifica la rebanada completa y rechaza bytes sobrantes. Con la característica `bytes` habilitada, se admite además `Bytes`.

### `Writer` y `Reader`

`Writer::new(&mut [u8])` escribe desde un buffer fijo; al exceder los límites devuelve `BufferFull`; `position` / `rewind` se usan para rellenar o reescribir, y `fill_u32_be` permite escribir la longitud en una posición reservada. `finish` devuelve la rebanada escrita.

`Reader::new(&[u8])` lee sin copia cero. `take(n)` devuelve una rebanada prestada, `take_rest` toma el resto, `array::<N>()` copia un arreglo de longitud fija y `skip` avanza. `position` / `remaining` / `is_empty` se usan para evaluar límites.

### Enteros de longitud variable

`varint::encoded_len` calcula el número de bytes LEB128; `Writer::varint` y `Reader::varint` escriben y leen, y la decodificación rechaza codificaciones no mínimas.

`varint::encode_quic` / `decode_quic` manejan el formato de prefijo de longitud de dos bits de RFC 9000; `quic_len` devuelve el número de bytes necesarios (1, 2, 4 u 8) y `QUIC_MAX` es el valor máximo.

### Funciones auxiliares

- `encode_vec` / `decode_vec`: codificación y decodificación de vectores con prefijo sin límite de cantidad; la capacidad de decodificación está acotada por los bytes restantes.
- `encode_slice` / `decode_vec_bounded`: para escenarios que requieren un límite explícito; la decodificación está acotada tanto por `max_len` como por los bytes restantes.
- `encode_to_vec`: escribe en un buffer recién asignado; ante `BufferFull` se duplica automáticamente.
- `encode_u32_framed`: escribe de una vez `[u32_be longitud | carga]`.
- `encode_vec_uninit`: escribe directamente en capacidad no inicializada, evitando la limpieza a cero.
