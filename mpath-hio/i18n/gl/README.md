# Camada de adaptación de transporte multipas baseado en hio

`mpath-hio` enlaza as sesións sans-I/O de [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) co tempo de execución de [hio](https://atomgit.com/net3/hio).

Unha tarefa reactor garde o estado da sesión; varias tarefas de envío e recepción impúlsan os enllaces subxacentes; os chamadores entre fíos comunícanse co reactor mediante manexos acoutados de fragmentos. Este crate só fai adaptación: pila de paxinas de copia nula, portadores UDP/TCP, muxiplexación de portos compartidos e anfitrión de furo, sen reimplementar o tempo de execución e a programación de hio.

## Comparación de rendemento

${ ./bench/overview.md }

## Uso e interfaces

```rust
//! Demostración de establecer unha sesión UDP multipas de dobre enlace nun tempo de execución hio e transmitir un fluxo.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // O servidor enlaza dous enlaces UDP no porto 0; só ocupa o porto tras o accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // O cliente enlaza dous enlaces no mesmo enderezo e establece dous camiños simétricos co enderezo real do servidor
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Ábrese un fluxo ordenado de alta velocidade; tras enviar, pecha a dirección de escritura con FIN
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

O código completo está en [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` e `LocalSlabPool`

`SlabPage` é unha páxina reutilizable procedente dunha área local á fío; `SLAB_CAP` é de 2 KiB. Implementa `mpath_link::OwnedBuf` e usa un cursor de cabeceira para rexistrar o espazo reservado:

- `clear` / `copy_from` / `try_copy_from`: reutiliza o mesmo bloque de memoria para reescribir o contido.
- `reserve_head` / `advance` / `unadvance`: engade cabeceiras e retírasas in situ no enlace, sen mover a carga útil.
- `prepare_for_rx` / `prepare_len`: ordena a lonxitude e o intervalo escribible antes de recibir.

`LocalSlabPool::new(prealloc)` preasigna a área; `take` obtén a páxina por defecto; `take_for(cap)` obtén a páxina máis pequena que sexa capaz de contener `cap`; `SlabPage` devólvese á pila inmediatamente ao `Drop`; `trim_idle_rss` devolve as páxinas físicas ao sistema cando está ocioso.

### Portadores UDP e TCP

`HioUdpLink` encapsula un socket UDP optimizado e implementa `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: socket único ou secuencia de portos.
- `bind_reuse_port`: permite a varios traballos en varios núcleos compartir o mesmo porto; o núcleo distribúe por fluxo.
- Na creación, detecta GSO e `UDP_GRO` de Linux; `with_mtu` sobrepón o MTU do camiño notificado.
- `set_ttl` configura o TTL IPv4 ou os saltos IPv6; `set_ecn` conmuta a marca ECN de saída.

`TcpLink` ofrece un fluxo fiable con enmarcado de `[lonxitude u16_be | carga útil]`, declara `LinkCaps::RELIABLE_STREAM` e, mediante unha cabeceira reservada de 2 bytes e adaptación de buffers de copia nula `BytesMut`, admite enmarcado bidireccional (tamén ofrece `recv_frame_bytes_mut` para extraer directamente un marco `BytesMut` controlado). `connect` establece o enlace; `connect_reuse` e `sim_open_reuse` soportan a apertura simultánea TCP; `TcpListener::bind` e `accept` aceptan conexións. `TcpError` e `TcpResult` resuman os erros.

### `HioMpConn` e `HioMpListener`

`HioMpConn` é un manexo de conexión para unha única sesión; o reactor subxacente segue en marcha ata pechar:

- `connect(link_li, peer_addr_li, cfg)`: o cliente chama; os camiños establécense en parellas `(link, peer_addr)`.
- `listen(link_li, cfg)`: o servidor establece sesión nun enlace xa enlazado.
- `from_punched(role, path_li, cfg)`: usa directamente o `PunchedPath` obtido por furo, mantendo a correspondencia un a un entre local e remoto.
- `handle()`: obtén o `&MpShardHandle` do traballo entre núcleos.
- `local_addr_li()`: enderezo de enlazo do enlace subxacente.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: engade camiños a unha sesión en execución.
- `path_delivered_li()` / `path_rx_byte_li()`: acumulación por camiño de bytes acked / RX.
- `telemetry()`: manexo non propietario para lectura de telemetría.
- `into_handle()`: consome o manexo e obtén o `MpShardHandle` para movemento entre fíos.

`HioMpListener::plan(addr, port_cnt, cfg)` só rexistra o plan de enlazo; ao `accept` enlaza portos dentro do tempo de execución hio e devolve un `HioMpConn<HioUdpLink>` de servidor; `plan_addr_li` pode reutilizar un enderezo especificado.

### Manexo de sesión compartida `MpSessionHandle`

Tanto `HioMpConn` como `MuxSessionHandle` reutilizan `MpSessionHandle` mediante `Deref`; os métodos de fluxo, datagramas, aperta mans e estatísticas só se implementan unha vez:

- `open_stream` / `send` / `recv`: fluxo fiable.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: datagramas non fiables.
- `close`: peche elegante.
- `wait_established` / `is_established`: agardar ou consultar a finalización do aperto de mans.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: estatísticas e instantánea de rutas.
- `handle()`: obter un `MpShardHandle`.

### `MpShardHandle`

Manipulación acoutado entre coroutinas entre núcleos e o reactor, que suporta `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, envío e recepción de datagramas e `close`. Evita levar o estado de sesión `Rc<RefCell<_>>` fóra do fío do reactor.

### `HioMpMux` e `MuxSessionHandle`

`HioMpMux` reutiliza o porto UDP compartido e un porto TCP de escoita segundo o ID de sesión obfusado:

- `new(udp_li, tcp_listener_li)`: iniciar o multiplexador dun fío.
- `register(key, cfg)`: rexistrar unha sesión cunha `ObfsKey` e devolver un `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: engadir un transportador de roving ou de retroceso a unha sesión existente.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: consultas da capa de xestión.
- `send_punch`: emitir un paquete de sondeo de punch obfusado desde o socket UDP compartido.
- `dial_mux_tcp`: marcar o porto TCP de escoita compartido do extremo remoto e completar a autenticación.

`MuxSessionHandle` é o manipulador dunha única sesión rexistrado dentro de `HioMpMux`:

- `session_id()`: número de sesión rexistrado.
- `path_cnt()`: número actual de rutas rexistradas a través do multiplexador.
- Os demais métodos de fluxos, datagramas, aperto de mans e estatísticas reutilizan `MpSessionHandle` mediante `Deref`.

`mux_driver_cfg`, `mux_runtime_builder` e `tcp_rx_cap` proporcionan a configuración recomendada no lado do servidor.

### Anfitrión de punch

`HioPunchHost` implementa `PunchHost` de [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), ofrece enlaaces UDP, pool de portos, apertura simultánea TCP, son e relóx, permitindo que as estratexias de punch se executen directamente sobre sockets reais.

`ObfsPunchHost::new(key, dir_client)` engade unha capa extra de [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) sobre el, permitindo que todas as estratexias de punch funcionen de forma transparente nun camiño obfuscado; `new_aead256` emprega chaves AES-256-GCM direccionais.

### Crate relacionada

- [hio](https://atomgit.com/net3/hio): tempo de execución asíncrono por completación a nivel de baixo nivel e sockets.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): máquina de estados do protocolo multiproto.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstractización de enlaces e trait de buffer.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): encapsulación de obfuscación e AEAD.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): estratexias de punch e coordinación.

## Detalle da avaliación de rendemento

${ ./bench/detail.md }
