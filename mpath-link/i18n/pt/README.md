# Link de datagrama sem vínculo de runtime

Define para a camada de transporte um modelo de link desacoplado da implementação de sockets: `LinkAddr` / `LinkMeta` descrevem endereço, MTU e capacidades; `AsyncLink` / `OwnedBuf` descrevem transmissão e recepção assíncronas com devolução de propriedade.

O motor multipath seleciona o link com base em `LinkAddr` e decide sobre processamento em lote, GSO, ECN e sondagem de MTU com base em `LinkCaps`, sem precisar saber se a camada subjacente é UDP, TCP, relay ou loopback em memória.

O formato wire é implementado por [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); o driver assíncrono pode se integrar a [hio](https://atomgit.com/net3/hio).

## Uso e interface

```rust
//! Demonstra a construção e a codificação/decodificação round-trip de `LinkAddr` e `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Após a codificação, a decodificação a partir do mesmo buffer deve restaurar o endereço por completo
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Ao vincular o link, as metainformações estáticas são preenchidas de uma vez
  let meta = LinkMeta {
    id: LinkId(1),
    kind: LinkKind::UdpV4,
    caps: LinkCaps::BATCH_SEND | LinkCaps::BATCH_RECV,
    mtu: 1472,
    gso_max_seg: 1,
    local: addr,
  };
  assert!(meta.kind.is_udp());
  Ok(())
}
```

### `LinkAddr` e `LinkMeta`

`LinkAddr` usa um layout unificado para representar diversos endereços de link: `kind`, `port_hint`, 16 bytes de `ip` (IPv4 armazenado como `::ffff:a.b.c.d`) e `scope_id`; a codificação de tamanho fixo ocupa `ADDR_WIRE_LEN` bytes.

`unspec(kind)` gera um endereço placeholder; `loopback_v4(port)` constrói um endereço de link de loopback IPv4 `127.0.0.1`, para uso em testes e benchmarks de loopback; `from_socket_addr` / `from_tcp_addr` constroem a partir de `SocketAddr`; `to_socket_addr` retorna resultado apenas para endereços UDP/TCP; `is_v4_mapped` verifica o prefixo de mapeamento IPv4.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` verificam se o endereço é globalmente roteável, excluindo trechos de rede privados, CGNAT, Fake-IP, loopback, link-local e endereços de documentação; `mpath-pubip` e `mpath-doh` reutilizam esse conjunto de verificações.

`LinkMeta` é uma descrição invariante após a vinculação: número do link `id`, tipo `kind`, capacidades `caps`, limite por pacote `mtu`, número máximo de segmentos GSO `gso_max_seg` e endereço local `local`.

### Codificação/decodificação opcional de IP

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` usam um marcador de família de 1 byte (`0` / `4` / `6`) + 4/16 bytes de endereço para codificar endpoints IPv4/IPv6 opcionais, para reutilização em mensagens de plano de controle de `bbb` e `msync`.

### `LinkKind` e `LinkCaps`

`LinkKind` abrange `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` e `Custom`; `is_udp` / `is_tcp` / `is_socket` são usados para ramificação.

`LinkCaps` é um campo de bits de capacidade `u16`:

- `BATCH_SEND` / `BATCH_RECV`: transmissão e recepção em lote.
- `GSO` / `GRO`: descarregamento de segmentação na transmissão e agregação na recepção.
- `ECN`: marcações ECN legíveis e graváveis.
- `IPV6`: link IPv6.
- `LOCAL_ONLY`: disponível apenas localmente.
- `RELIABLE_STREAM`: transportador de fluxo confiável e ordenado, dispensando retransmissão em nível de pacote e controle de congestionamento.
- `MULTIPLEX_RELAY`: formato de quadro multiplexado em relay.
- `MAY_FRAGMENT`: não é possível garantir ausência de fragmentação, dispensando a sondagem ascendente de MTU.

### `RxMeta`

Metadados de conclusão da recepção: `len` para bytes válidos, `src` para o endereço do par, `gso_seg` para o número de segmentos agregados, `ecn` para o bit ECN, `head` para o deslocamento inicial do texto simples e `buf_idx` para o índice do slot. `plain` constrói o valor padrão sem informações de offload.

### `AsyncLink` e `OwnedBuf`

`OwnedBuf` é a abstração de propriedade para buffers de pool: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (retorna `false` se a capacidade for insuficiente), `truncate`, `capacity`, e opcionalmente `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` já implementa essa trait.

`AsyncLink<B: OwnedBuf>` não se vincula a runtime, e o future retornado não possui a restrição `Send`:

- `meta`: retorna `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: após a transmissão/recepção, devolve o buffer, retornando `(resultado, buf)`.
- `recv_meta_from(buf)`: inclui `RxMeta`; `recv_meta_bytes` recebe diretamente em `BytesMut`; backends não suportados retornam `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: caminhos rápidos não bloqueantes; `None` indica `WouldBlock` ou não suportado.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: reserva de cabeçalho, encapsulamento in-place e envio do buffer já preparado.
