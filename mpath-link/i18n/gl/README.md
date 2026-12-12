# Ligazón de datagramas sen tempo de execución

Defínese para a capa de transporte un modelo de ligazón desacoplado da implementación dos sockets: `LinkAddr` / `LinkMeta` describen o enderezo, o MTU e as capacidades, mentres que `AsyncLink` / `OwnedBuf` describen a recepción e transmisión asíncronas con devolución da propiedade.

O motor multipath selecciona a ligazón segundo `LinkAddr` e decide o procesamento por lotes, GSO, ECN e a exploración do MTU segundo `LinkCaps`, sen necesidade de saber se a capa subxacente é UDP, TCP, un retransmisor ou un bucle de memoria.

O formato de fío está implementado por [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); o controlador asíncrono pode conectarse a [hio](https://atomgit.com/net3/hio).

## Uso e interfaces

```rust
//! Demostración da construción e da codificación/decodificación de ida e volta de `LinkAddr` e `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Tras codificar, decodifícase desde o mesmo búfer; o enderezo debe restaurarse por completo
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Ao vincular a ligazón, cóbrese unha vez a metainformación estática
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

`LinkAddr` representa diversos enderezos de ligazón cunha disposición unificada: `kind`, `port_hint`, 16 bytes `ip` (IPv4 almacénase como `::ffff:a.b.c.d`) e `scope_id`; codifícase a lonxitude fixa en `ADDR_WIRE_LEN` bytes.

`unspec(kind)` xera un enderezo de marcador de posición; `loopback_v4(port)` constrúe o enderezo de ligazón de bucle IPv4 `127.0.0.1`, para probas e benchmarks de bucle; `from_socket_addr` / `from_tcp_addr` constrúen a partir de `SocketAddr`; `to_socket_addr` só devolve resultado para enderezos UDP/TCP; `is_v4_mapped` comproba o prefixo de mapeo IPv4.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` comproban se o enderezo é enrutable globalmente, excluíndo redes privadas, CGNAT, Fake-IP, bucle, enderezos de enlace local e enderezos de documentación; `mpath-pubip` e `mpath-doh` reutilizan este conxunto de comprobacións.

`LinkMeta` é unha descrición que non cambia tras a vinculación: o identificador da ligazón `id`, o tipo `kind`, as capacidades `caps`, o límite máximo por paquete `mtu`, o número máximo de segmentos GSO `gso_max_seg` e o enderezo local `local`.

### Codificación/decodificación opcional de IP

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` empregan un marcador de familia dun byte (`0` / `4` / `6`) + 4/16 bytes de enderezo para codificar opcionalmente un extremo IPv4/IPv6, reutilizándose nas mensaxes do plano de control de `bbb` e `msync`.

### `LinkKind` e `LinkCaps`

`LinkKind` abrangue `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` e `Custom`; `is_udp` / `is_tcp` / `is_socket` úsanse para ramificar.

`LinkCaps` é un campo de bits de capacidades `u16`:

- `BATCH_SEND` / `BATCH_RECV`: envío e recepción por lotes.
- `GSO` / `GRO`: descarga de segmentación no envío e agregación na recepción.
- `ECN`: permite ler e escribir os marcadores ECN.
- `IPV6`: ligazón IPv6.
- `LOCAL_ONLY`: dispoñible só no equipo local.
- `RELIABLE_STREAM`: transporte de fluxo fiable e ordenado; omite a retransmisión por paquete e o control de congestión.
- `MULTIPLEX_RELAY`: formato de trama multiplexada para retransmisión.
- `MAY_FRAGMENT`: non se pode garantir que non haxa fragmentación; omite a exploración ascendente do MTU.

### `RxMeta`

Metainformación ao completar a recepción: `len` (bytes válidos), `src` (enderezo do extremo oposto), `gso_seg` (número de segmentos agregados), `ecn` (bits ECN), `head` (desprazamento inicial do texto claro) e `buf_idx` (índice da fenda). `plain` constrúe o valor predeterminado sen información de descarga.

### `AsyncLink` e `OwnedBuf`

`OwnedBuf` é unha abstracción de propiedade para búferes agrupados: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (devolve `false` se non hai capacidade suficiente), `truncate`, `capacity` e, opcionalmente, `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` xa implementa este trazo.

`AsyncLink<B: OwnedBuf>` non vincula o tempo de execución; os futuros devoltos non levan a restrición `Send`:

- `meta`: devolve `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: tras enviar ou recibir, devolve o búfer; o resultado é `(resultado, buf)`.
- `recv_meta_from(buf)`: inclúe `RxMeta`; `recv_meta_bytes` recibe directamente nun `BytesMut`; os backends que non o admiten devolven `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: rutas rápidas non bloqueantes; `None` indica `WouldBlock` ou falta de compatibilidade.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: reserva de cabeceira, encapsulado no lugar e envío do búfer xa preparado.
