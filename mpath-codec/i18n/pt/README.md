# Codificação binária leve

`mpath-codec` fornece primitivas de codificação/decodificação em big-endian escritas à mão para protocolos de transporte: inteiros de comprimento fixo, inteiros variáveis LEB128 canônicos, inteiros variáveis com prefixo de dois bits RFC 9000 QUIC e um `Reader` que permite fatiamento com zero-cópia.

Tipos personalizados são integrados por meio dos traits `Encode` / `Decode`, sem dependência de frameworks de serialização e sem alocação de buffers intermediários.

## Uso e interfaces

```rust
//! Demonstração de codificação/decodificação em ida-e-volta com Writer/Reader e inteiros variáveis do QUIC.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Escreve inteiro variável LEB128 canônico e string
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Lê de volta do mesmo buffer com zero-cópia
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // Inteiro variável com prefixo de dois bits RFC 9000 QUIC
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` e `Decode`

`Encode::encode(&self, w: &mut Writer)` escreve no buffer do chamador; `Decode::decode(&mut Reader)` lê de uma fatia.

Implementado para inteiros de comprimento fixo, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` e tuplas binárias. Cadeias de bytes e strings têm comprimento LEB128 prefixado; `Option` é marcado com `0` / `1`; inteiros sempre em big-endian.

`decode_exact` decodifica a fatia inteira e rejeita bytes residuais. Com o recurso `bytes` habilitado, adiciona suporte a `Bytes`.

### `Writer` e `Reader`

`Writer::new(&mut [u8])` escreve a partir de um buffer fixo; exceder os limites retorna `BufferFull`; `position` / `rewind` servem para preencher ou reescrever, e `fill_u32_be` permite completar o comprimento em posição reservada. `finish` retorna a fatia escrita.

`Reader::new(&[u8])` lê com zero-cópia. `take(n)` retorna uma fatia emprestada, `take_rest` obtém a porção restante, `array::<N>()` copia arrays de tamanho fixo e `skip` avança. `position` / `remaining` / `is_empty` são usados para verificação de limites.

### Inteiros de comprimento variável

`varint::encoded_len` calcula o número de bytes LEB128; `Writer::varint` e `Reader::varint` realizam escrita e leitura, sendo a decodificação rejeitada caso a codificação não seja a mais curta.

`varint::encode_quic` / `decode_quic` tratam o formato de prefixo de comprimento de dois bits da RFC 9000; `quic_len` retorna o número de bytes necessários (1, 2, 4 ou 8); `QUIC_MAX` é o valor máximo.

### Funções auxiliares

- `encode_vec` / `decode_vec`: codificação/decodificação de vetores prefixados sem limite de quantidade; a capacidade de decodificação é restrita pelos bytes restantes.
- `encode_slice` / `decode_vec_bounded`: para cenários que exigem limite explícito; a decodificação é restrita tanto por `max_len` quanto pelos bytes restantes.
- `encode_to_vec`: escreve em buffer alocado dinamicamente; ao encontrar `BufferFull`, dobra a capacidade automaticamente.
- `encode_u32_framed`: escreve `[u32_be comprimento | carga]` de uma só vez.
- `encode_vec_uninit`: escreve diretamente na capacidade não inicializada, evitando zeramento.
