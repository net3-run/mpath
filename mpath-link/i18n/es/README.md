# Enlace de datagramas sin tiempo de ejecución

Define un modelo de enlace desacoplado de la implementación de sockets para la capa de transporte: `LinkAddr` / `LinkMeta` describen la dirección, el MTU y las capacidades, mientras que `AsyncLink` / `OwnedBuf` describen la recepción y transmisión asíncronas mediante devolución de propiedad.

El motor de rutas múltiples selecciona el enlace según `LinkAddr` y decide sobre el procesamiento por lotes, GSO, ECN y la detección de MTU según `LinkCaps`, sin necesidad de conocer si el subyacente es UDP, TCP, un relé o un bucle de memoria.

El formato de línea está implementado por [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); el controlador asíncrono puede conectarse a [hio](https://atomgit.com/net3/hio).

## Uso e interfaz

```rust
//! Demuestra la construcción y la codificación/decodificación de ida y vuelta de `LinkAddr` y `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Tras codificar y decodificar desde el mismo búfer, la dirección debe restaurarse por completo
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Al vincular el enlace, se completa una vez la metainformación estática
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

### `LinkAddr` y `LinkMeta`

`LinkAddr` utiliza un diseño unificado para representar diversas direcciones de enlace: `kind`, `port_hint`, 16 bytes para `ip` (IPv4 almacenado como `::ffff:a.b.c.d`) y `scope_id`; su codificación de longitud fija ocupa `ADDR_WIRE_LEN` bytes.

`unspec(kind)` genera una dirección de marcador de posición; `loopback_v4(port)` construye una dirección de bucle IPv4 `127.0.0.1` para el enlace, destinada a pruebas y referencias de bucle; `from_socket_addr` / `from_tcp_addr` la construyen a partir de `SocketAddr`; `to_socket_addr` solo devuelve un resultado para direcciones UDP/TCP; `is_v4_mapped` comprueba el prefijo de mapeo IPv4.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` determinan si la dirección es enrutable globalmente, excluyendo rangos privados, CGNAT, Fake-IP, bucle, enlace local y direcciones documentales; `mpath-pubip` y `mpath-doh` reutilizan este conjunto de comprobaciones.

`LinkMeta` es una descripción que no cambia tras la vinculación: el identificador del enlace `id`, el tipo `kind`, las capacidades `caps`, el límite máximo por paquete `mtu`, el número máximo de segmentos GSO `gso_max_seg` y la dirección local `local`.

### Codificación/decodificación opcional de IP

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` utiliza un marcador de familia de 1 byte (`0` / `4` / `6`) más 4/16 bytes para codificar opcionalmente un punto final IPv4/IPv6, reutilizándose en los mensajes de plano de control de `bbb` y `msync`.

### `LinkKind` y `LinkCaps`

`LinkKind` abarca `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` y `Custom`; `is_udp` / `is_tcp` / `is_socket` se emplean para la bifurcación.

`LinkCaps` es un campo de bits de capacidades de `u16`:

- `BATCH_SEND` / `BATCH_RECV`: recepción y transmisión por lotes.
- `GSO` / `GRO`: descarga de segmentación en envío y agregación en recepción.
- `ECN`: permite leer y escribir marcadores ECN.
- `IPV6`: enlace IPv6.
- `LOCAL_ONLY`: disponible solo en el equipo local.
- `RELIABLE_STREAM`: transporta un flujo fiable y ordenado, omitiendo retransmisiones a nivel de paquete y control de congestión.
- `MULTIPLEX_RELAY`: formato de trama multiplexada para relés.
- `MAY_FRAGMENT`: no se puede garantizar la ausencia de fragmentación; se omite la detección ascendente del MTU.

### `RxMeta`

Metainformación al completar la recepción: `len` para los bytes válidos, `src` para la dirección del extremo opuesto, `gso_seg` para el número de segmentos agregados, `ecn` para el bit ECN, `head` para el desplazamiento inicial del texto plano y `buf_idx` para el índice de la ranura. `plain` construye un valor predeterminado sin información de descarga.

### `AsyncLink` y `OwnedBuf`

`OwnedBuf` es una abstracción de propiedad para búferes agrupados: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (devuelve `false` si no hay capacidad suficiente), `truncate`, `capacity`, y opcionalmente `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` ya implementa esta característica.

`AsyncLink<B: OwnedBuf>` no se vincula al tiempo de ejecución y los futuros devueltos no llevan la restricción `Send`:

- `meta`: devuelve `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: tras enviar o recibir, devuelve el búfer; devuelve `(resultado, buf)`.
- `recv_meta_from(buf)`: incluye `RxMeta`; `recv_meta_bytes` recibe directamente en `BytesMut`; los backends que no lo admiten devuelven `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: rutas rápidas no bloqueantes; `None` indica `WouldBlock` o falta de compatibilidad.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: reserva espacio inicial, encapsula in situ y envía búferes ya preparados.
