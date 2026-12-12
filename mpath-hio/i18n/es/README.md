# Capa de adaptación de transferencia multipath basada en hio

`mpath-hio` conecta las sesiones de sans-I/O de [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) al runtime de [hio](https://atomgit.com/net3/hio).

Una tarea del reactor mantiene el estado de la sesión; varias tareas de envío y recepción impulsan los enlaces subyacentes; los llamadores interhilos se comunican con el reactor mediante un descriptor de fragmentos acotado. Este crate solo realiza la adaptación: piscina de páginas con copia cero, portadores UDP/TCP, multiplexación de puertos compartidos y host de perforación; no reimplementa el runtime ni la programación de hio.

## Comparación de rendimiento

${ ./bench/overview.md }

## Uso e interfaz

```rust
//! Demuestra el establecimiento de una sesión multipath UDP de doble enlace en el runtime de hio y la transmisión de un flujo.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // El servidor enlaza dos enlaces UDP en el puerto 0; solo reserva el puerto real tras accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // El cliente enlaza dos enlaces en la misma dirección y establece dos rutas simétricas hacia la dirección real del servidor
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Abre un flujo ordenado de alto rendimiento; tras enviar, cierra la dirección de escritura con FIN inmediatamente
    let stream = client
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;
    client
      .handle()
      .send(stream, Bytes::from_static(b"hello mpath-hio"), true)
      .await?;

    let chunk = server
      .handle()
      .recv()
      .await
      .ok_or_else(|| io::Error::other("no chunk"))?;
    println!("Recibidos {} bytes", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Véase el código completo en [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` y `LocalSlabPool`

`SlabPage` es una página reutilizable de una arena local al hilo; `SLAB_CAP` es de 2 KiB. Implementa `mpath_link::OwnedBuf` y registra el espacio reservado mediante un cursor de cabecera:

- `clear` / `copy_from` / `try_copy_from`: reescribe el contenido reutilizando el mismo bloque de memoria.
- `reserve_head` / `advance` / `unadvance`: añade o retira cabecera in situ en el enlace sin mover la carga.
- `prepare_for_rx` / `prepare_len`: organiza la longitud y el intervalo reescribible antes de la recepción.

`LocalSlabPool::new(prealloc)` preasigna el arena, `take` toma la página predeterminada, `take_for(cap)` toma la página más pequeña que puede contener `cap`, `SlabPage` se devuelve inmediatamente al pool con `Drop`, `trim_idle_rss` devuelve las páginas físicas al sistema cuando está inactivo.

### Portadores UDP y TCP

`HioUdpLink` envuelve un socket UDP optimizado e implementa `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: socket único o secuencia de puertos.
- `bind_reuse_port`: comparte el mismo puerto entre workers multinúcleo; el kernel distribuye por flujo.
- En la construcción se detecta GSO y `UDP_GRO` de Linux; `with_mtu` sobrescribe el MTU del camino anunciado.
- `set_ttl` configura el TTL de IPv4 o los saltos de IPv6; `set_ecn` alterna la marca ECN de salida.

`TcpLink` proporciona un flujo fiable con segmentación en `[u16_be longitud | carga útil]`, declara `LinkCaps::RELIABLE_STREAM` y, mediante un encabezado reservado de 2 bytes y `BytesMut` de copia cero, adapta el búfer para admitir el envío y la recepción segmentados (además, ofrece `recv_frame_bytes_mut` para extraer directamente marcos `BytesMut` controlables). `connect` establece la conexión; `connect_reuse` y `sim_open_reuse` permiten abrir simultáneamente conexiones TCP; `TcpListener::bind` y `accept` aceptan conexiones entrantes. `TcpError` y `TcpResult` agrupan los errores.

### `HioMpConn` y `HioMpListener`

`HioMpConn` es un descriptor de conexión de sesión única; el reactor subyacente sigue operando hasta el cierre:

- `connect(link_li, peer_addr_li, cfg)`: el cliente marca; las rutas se establecen por pares `(link, peer_addr)`.
- `listen(link_li, cfg)`: el servidor crea la sesión en un enlace ya enlazado.
- `from_punched(role, path_li, cfg)`: usa directamente el `PunchedPath` obtenido por perforación, manteniendo la correspondencia uno a uno entre local y remoto.
- `handle()`: obtiene un `&MpShardHandle` interworker multinúcleo.
- `local_addr_li()`: dirección de enlazado del enlace subyacente.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: añade rutas en caliente a una sesión en ejecución.
- `path_delivered_li()` / `path_rx_byte_li()`: acumula bytes ACK / RX por ruta.
- `telemetry()`: descriptor no poseedor para lectura de telemetría.
- `into_handle()`: consume el descriptor y obtiene `MpShardHandle` para moverlo entre hilos.

`HioMpListener::plan(addr, port_cnt, cfg)` solo registra el plan de enlazado; en `accept` se enlazan los puertos dentro del runtime de hio y se devuelve un `HioMpConn<HioUdpLink>` del servidor; `plan_addr_li` puede reutilizar una dirección especificada.

### Descriptor de sesión compartida `MpSessionHandle`

`HioMpConn` y `MuxSessionHandle` reutilizan `MpSessionHandle` a través de `Deref`; los métodos de flujo, datagrama, negociación y estadísticas se implementan una sola vez:

- `open_stream` / `send` / `recv`: flujo fiable.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: datagrama no fiable.
- `close`: cierre elegante.
- `wait_established` / `is_established`: espera o consulta la finalización de la negociación.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: estadísticas e instantánea por ruta.
- `handle()`: obtiene `MpShardHandle`.

### `MpShardHandle`

Descriptor acotado entre la coroutine multinúcleo y el reactor, que admite `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, envío y recepción de datagramas y `close`. Evita sacar el estado de sesión `Rc<RefCell<_>>` del hilo del reactor.

### `HioMpMux` y `MuxSessionHandle`

`HioMpMux` reutiliza un puerto UDP compartido y un puerto TCP de escucha por ID de sesión cifrado:

- `new(udp_li, tcp_listener_li)`: inicia un multiplexor de un solo hilo.
- `register(key, cfg)`: registra una sesión con `ObfsKey` y devuelve un `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: engancha un portador itinerante o de respaldo a una sesión existente.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: consultas de la capa de administración.
- `send_punch`: emite un paquete de sondeo de perforación cifrado desde el socket UDP compartido.
- `dial_mux_tcp`: marca hacia el puerto TCP de escucha compartido del par y completa la autenticación.

`MuxSessionHandle` es un descriptor de sesión única registrado dentro de `HioMpMux`:

- `session_id()`: identificador de la sesión registrada.
- `path_cnt()`: número actual de rutas registradas a través del multiplexor.
- Los demás métodos de flujo, datagrama, negociación y estadísticas se reutilizan vía `Deref` de `MpSessionHandle`.

`mux_driver_cfg`, `mux_runtime_builder` y `tcp_rx_cap` proporcionan la configuración recomendada del servidor.

### Host de perforación

`HioPunchHost` implementa `PunchHost` de [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) y ofrece enlazado UDP, piscina de puertos, apertura simultánea TCP, sueño y reloj, de modo que las estrategias de perforación pueden ejecutarse directamente sobre sockets reales.

`ObfsPunchHost::new(key, dir_client)` encapsula un nivel adicional de [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) para que todas las estrategias de perforación funcionen de forma transparente sobre el enlace cifrado; `new_aead256` usa una clave direccional AES-256-GCM.

### Crates relacionados

- [hio](https://atomgit.com/net3/hio): runtime asíncrono de bajo nivel orientado a la finalización y sockets.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): máquina de estados del protocolo multipath.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstracción de enlace y trait de búfer.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): cifrado y encapsulamiento AEAD.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): estrategias de perforación y coordinación.

## Detalle de las pruebas de rendimiento

${ ./bench/detail.md }
