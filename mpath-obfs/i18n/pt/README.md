# Ofuscação e desmultiplexação de pacotes baseadas em `ihash`

`mpath-obfs` fornece ofuscação de fluxo leve, verificação de integridade de etiquetas e roteamento de sessão `O(1)` em portas compartilhadas para transmissão multipath. Combinado com o [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link), ele pode encapsular diretamente qualquer link assíncrono de cópia zero.

O protocolo fornece dois tipos fixos de cabeçalho: o modo de ofuscação de fluxo `ihash` tem 20 bytes (`wire_sid(8) | nonce(8) | tag(4)`), enquanto o modo AEAD (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) tem 32 bytes (incluindo uma etiqueta de autenticação adicional de 16 bytes). Ambos suportam a desmultiplexação de sessões `O(1)` em portas fixas compartilhadas.

## Comparação de desempenho

${ ./bench/overview.md }

## Uso e interface

```rust
//! Demonstração de encapsulamento no local com `ObfsKey`, identificação de sessão `O(1)` e desencapsulamento no local.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Ofusca o texto simples no local e escreve o cabeçalho de ofuscação e a etiqueta de verificação nos primeiros 20 bytes.
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // O multiplexador de porta compartilhada pode extrair o identificador da sessão em O(1) sem manter o estado completo da sessão.
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Verifica a etiqueta e restaura o slice de texto simples no local.
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

O código completo está em [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` e formato de quadro

- `ObfsKey::from_uuid(uuid)`: deriva o ID de roteamento da sessão, a semente da etiqueta e o sal de número aleatório a partir de um UUID de sessão de 16 bytes.
- `ObfsKey::peek_session_id(pkt)`: recupera o `session_id()` a partir do cabeçalho de 20 bytes sem descriptografar a carga útil.
- `seal_in_place` / `seal_into`: no modo `ihash`, gera um nonce diferenciado por direção, um fluxo de chave XOR e uma etiqueta de 32 bits; quando o `ObfsMode` ativa o AEAD, também fornece `seal_aead_in_place`, `seal_aead256_in_place` e `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: verifica o ID da sessão e a etiqueta de 32 bits, realizando a desofuscação no local.
- `open_in_place_table`: além das verificações acima, adiciona um bit de direção e uma tabela de replay para múltiplos remetentes, adequado para o lado do servidor reutilizar uma única tabela para caminhos de roaming da mesma sessão.

### Encapsulador de link `ObfsLink`

Implementa a trait `AsyncLink<B>` do [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- Os processos de envio e recebimento são processados e verificados no local dentro do `OwnedBuf` fornecido pelo chamador, sem alocar buffers adicionais no heap.
- `recv_meta_bytes` desencapsula diretamente no local em um `BytesMut`, permitindo que fragmentos GRO compartilhem a mesma memória de recebimento; `try_recv_mmsg` verifica no local e entrega os dados sem cópia através de `RxMeta::head` e `buf_idx`.
- Através de `new_aead`, `new_aead256`, `new_aead256_shared` e `new_aegis`, é possível habilitar AES-128-GCM, AES-256-GCM direcional com chaves rotativas compartilhadas ou AEGIS-128L, fornecendo respectivamente `open_aead_in_place`, `open_aead256_in_place` e `open_aegis_in_place`.
- Todos os construtores habilitam por padrão a verificação de direção e uma janela deslizante de replay de 2048 bits; a tabela de replay cresce conforme necessário a partir de 8 remetentes, cobrindo o fan-out de multipath e detecção de hole punching do lado do servidor. O recurso só deve ser desativado com `without_replay_guard` se verificações equivalentes já forem feitas na camada superior.
- Todos os construtores usam `getrandom` para atribuir um ID de remetente independente de 23 bits a cada link, evitando que caminhos irmãos da mesma sessão reutilizem o mesmo nonce; `with_tx_ctr` sobrescreve apenas os 40 bits inferiores do número de sequência do pacote e retorna `mpath_link::Error::NonceExhausted` quando esgotado.
- Transmite transparentemente a capacidade de envio em lote `send_many` e Linux GSO do link subjacente.

## Detalhes da avaliação de desempenho

${ ./bench/detail.md }
