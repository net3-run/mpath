# Codificación e descodificación binaria lixeira

`mpath-codec` fornece primitivas manuscritas de codificación e descodificación big-end para protocolos de transmisión: enteiros de lonxitude fixa, enteiros de lonxitude variable LEB128 canónicos, enteiros de lonxitude variable con prefixo de dous bits QUIC RFC 9000, e un `Reader` con recortes sen copia.

Acceda a tipos personalizados mediante os traits `Encode` / `Decode`, sen depender de marcos de serialización nin de asignar búfers intermedios.

## Uso e interfaces

```rust
//! Demostración de codificación/descodificación de ida e volta entre Writer/Reader e enteiros de lonxitude variable QUIC.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Escribe enteiros de lonxitude variable LEB128 canónicos e cadenas
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Lée de novo do mesmo búfer sen copia
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // Enteiros de lonxitude variable con prefixo de dous bits QUIC RFC 9000
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` e `Decode`

`Encode::encode(&self, w: &mut Writer)` escribe no búfer do chamador; `Decode::decode(&mut Reader)` le dun recorte.

Implantado para enteiros de lonxitude fixa, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` e parellos. As cadenas de bytes e de texto levan unha lonxitude LEB128 prefixada; `Option` marcase con `0` / `1`; os enteiros son sempre big-end.

`decode_exact` descodifica o recorte completo e rexeita bytes sobrantes. Coa característica `bytes` activada, soporta ademais `Bytes`.

### `Writer` e `Reader`

`Writer::new(&mut [u8])` escribe nun búfer fixo; se sobrepasa o límite, devolve `BufferFull`; `position` / `rewind` permite reescribir ou preencher, e `fill_u32_be` permite completar a lonxitude nun espazo reservado. `finish` devolve o recorte escrito.

`Reader::new(&[u8])` lee sen copia. `take(n)` devolve un recorte prestado, `take_rest` obtén a parte restante, `array::<N>()` copia un array de lonxitude fixa, e `skip` avanza. `position` / `remaining` / `is_empty` serven para comprobar límites.

### Enteiros de lonxitude variable

`varint::encoded_len` calcula o número de bytes LEB128; `Writer::varint` e `Reader::varint` escriben e lén, e a descodificación rexeita codificacións non mínimas.

`varint::encode_quic` / `decode_quic` manexan o formato de prefixo de lonxitude de dous bits da RFC 9000; `quic_len` devolve os bytes necesarios (1, 2, 4 ou 8) e `QUIC_MAX` é o valor máximo.

### Funcións auxiliares

- `encode_vec` / `decode_vec`: codificación e descodificación de vectores con prefixo sen límite de cantidade; a capacidade de descodificación restrinxease polos bytes restantes.
- `encode_slice` / `decode_vec_bounded`: para cenarios que requiren un límite explícito; a descodificación restrinxease por `max_len` e polos bytes restantes.
- `encode_to_vec`: escribe nun búfer novo asignado e multiplica automaticamente ao encontrarse con `BufferFull`.
- `encode_u32_framed`: escribe dunha vez `[lonxitude u32_be | carga]`.
- `encode_vec_uninit`: escribe directamente na capacidade non inicializada, evitando a limpeza en cero.
