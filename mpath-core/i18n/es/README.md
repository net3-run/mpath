# Protocolo de transporte fiable multiruta

`MpSession` es una máquina de estados de transporte fiable multiruta sin E/S: el llamante introduce los datagramas recibidos junto con un `Instant` y extrae los datagramas pendientes de envío. La negociación inicial, los espacios de numeración de paquetes independientes por ruta, la retransmisión selectiva entre rutas, la planificación de flujos y el control de congestión se realizan dentro de la máquina de estados.

Una misma sesión puede seleccionar el canal de envío `Control` / `Highspeed` / `Smooth` para cada flujo, y cada ruta mantiene dos canales de control de congestión, uno de alta velocidad y otro suave. Las rutas pueden añadirse, retirarse, sustituirse in situ y revincularse, lo que permite utilizar varias interfaces de red, itinerancia y conmutación por error.

El núcleo no depende de ningún entorno de ejecución asíncrono. El formato de transmisión reutiliza [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), los algoritmos de congestión reutilizan [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), y los controladores asíncronos se encuentran en [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) y [hio](https://atomgit.com/net3/hio).

## Rendimiento

${ ./bench/overview.md }

## Uso e interfaces

```rust
//! Demuestra cómo establecer dos extremos `MpSession` sin entorno de ejecución sobre colas de bucle local en memoria e intercambiar datos entre ellos.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Extrae los datagramas pendientes de envío de esta ronda y los entrega al extremo remoto paquete a paquete
  let mut q = VecDeque::new();
  src.poll_transmit(now, &mut |_, buf| {
    q.push_back(buf.to_vec());
    buf.len()
  });
  while let Some(pkt) = q.pop_front() {
    if dst.path_cnt() == 0 && (dst.role() == Role::Server || dst.is_known_peer(src_addr)) {
      let _ = dst.add_path_with_caps(0, src_addr, LinkCaps::NONE, now);
    }
    let _ = dst.on_datagram(0, &pkt, now);
  }
}

fn main() -> aok::Result<()> {
  let mut now = Instant::now();
  let cli_addr = LinkAddr::loopback_v4(40001);
  let srv_addr = LinkAddr::loopback_v4(40002);

  // El servidor preconfigura el puerto local y el cliente añade activamente la ruta del servidor
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Realiza la negociación inicial de ida y vuelta hasta que ambos extremos entran en Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Abre un flujo ordenado de alta velocidad, escribe datos y finaliza
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Impulsa el reensamblado del extremo remoto y extrae los bloques completos
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if let Some(chunk) = server.poll_chunk() {
      assert_eq!(chunk.data.as_ref(), b"hello mp");
      break;
    }
    now += Duration::from_millis(2);
  }

  client.close(CloseReason::Normal, now);
  pump(&mut client, &mut server, cli_addr, now);
  Ok(())
}
```

### `MpSession`

`new(role, cfg, local_port_li, now)` crea una sesión; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps` y `peer_mtu` consultan el estado de la conexión.

La entrada de datos se realiza mediante `on_datagram(path_id, &[u8], now)` y su variante sin copias `on_datagram_bytes(path_id, Bytes, now)`, cuyo valor de retorno es el número de bytes consumidos. La salida de datos se realiza mediante `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, o bien con `poll_transmit_into` de `TxSink`, que escribe in situ en el grupo de búferes del llamante. `next_timer(now)` devuelve el próximo instante que requiere procesamiento.

Interfaz de flujos: `open_stream(class, ordered)` crea un flujo, `queue_send` / `queue_send_or_return` escriben datos, `finish_stream` finaliza el envío, `poll_chunk` obtiene un `Chunk { stream, data, fin }`, y `set_stream_class` permite cambiar in situ el canal de un flujo activo.

Los datagramas no fiables de ámbito de sesión se gestionan mediante `max_datagram_payload`, `queue_datagram` y `poll_datagram`.

### Gestión de rutas

`add_path` / `add_path_with_caps` / `add_path_with_meta` añaden rutas y devuelven su identificador. `add_path_with_meta` selecciona la MTU inicial y el límite de sondeo según la familia de direcciones: IPv4 parte de 1340 bytes con un límite de 1472, IPv6 parte de 1200 bytes con un límite de 1452, y la sugerencia de tramas gigantes puede llegar a 8972. Con `MAY_FRAGMENT`, se omite el sondeo ascendente; cuando se admite el modo sin fragmentación, `on_path_emsgsize` reduce el límite superior con cero RTT y después el sondeo asciende por mesetas y con pasos de parada temprana. Si los paquetes pequeños se transmiten con normalidad pero los grandes se pierden de forma consecutiva, se considera que hay un agujero negro; la MTU vuelve a 1200 y se reanuda el sondeo con retrocesos de 3, 8, 15 y 30 segundos.

- `add_path_at` utiliza un enlace nuevo para hacerse cargo in situ de una ranura retirada, conservando el estado de numeración de paquetes del enlace.
- `retire_path` / `retire_stale_path` retiran la ruta especificada o una que lleve mucho tiempo sin responder, y `free_path_slot_cnt` consulta las ranuras recuperables.
- `rebind_path` vuelve a vincular la ruta al extremo remoto tras un cambio de dirección, y `find_rebind_path` busca rutas que puedan revincularse.
- `on_path_lost` marca una ruta como perdida y `drain_path` la cierra tras drenar los paquetes en tránsito.
- `register_peer_addr` / `is_known_peer` mantienen las direcciones aceptables del extremo remoto, y `observed_addr` / `announce_observed_addr` gestionan las direcciones observadas por NAT.

### Flujos, congestión y datagramas

`StreamClass` se divide en `Control` (señalización y directorios), `Highspeed` (transferencias masivas en primer plano) y `Smooth` (segundo plano y baja latencia); el orden de planificación es `Control > Highspeed > Smooth`, y `Smooth` mantiene una cuota mínima para evitar la inanición. `set_congestion_mode(mode, now)` cambia el modo de `mpath-cc` en todas las rutas no fiables.

`PathState` puede ser `Probe`, `Active`, `Standby`, `Draining` o `Closed`, e `is_live` determina si aún puede transportar tráfico. `CloseReason` distingue entre cierre normal, tiempo de espera agotado, ocupado, error de protocolo, rechazo, incompatibilidad de versión e incompatibilidad de sesión, entre otros.

### Observabilidad

`stats()` devuelve `SessionStats`, que incluye el estado, el identificador de sesión, el número de rutas, el número de rutas activas, la ventana y los bytes en tránsito, la tasa de entrega y la tasa de espaciado de paquetes, el `srtt` mínimo, el retardo máximo de cola, la peor tasa de pérdida de paquetes, el número de paquetes retransmitidos, el búfer de recepción y la cola de envío.

`path_stat_into(&mut Vec<PathStat>)` rellena instantáneas de cada ruta, cuyos campos incluyen `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte` y `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered` y `path_rx_byte` ofrecen consultas individuales.

### Formato de transmisión y FEC

El módulo `wire` exporta la cabecera de paquete de 11 bytes, tramas componibles y tipos como `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` y `PacketKind`, lo que permite construir o inspeccionar paquetes sin depender de una sesión.

El módulo `fec` exporta `FecEncoder`, `FecDecoder` y `FecParityFrame`, y proporciona corrección de errores hacia adelante por grupos fuera de la sesión; `fec_group_len` y `fec_parity_cnt` de `MpConfig` controlan la proporción predeterminada dentro de la sesión.

### Configuración

| Campo                              | Valor predeterminado | Significado                                                  |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472          | MTU inicial y máxima                                         |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB       | Ventana de sesión                                            |
| `path_max`                         | 32                   | Número máximo de rutas                                       |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16            | Retardo y reducción de frecuencia de las confirmaciones      |
| `keepalive` / `idle_timeout`       | 15 s / 60 s          | Mantenimiento de conexión y tiempo de espera por inactividad |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0                | Agrupación FEC y número de paquetes de paridad               |
| `cc`                               | Predeterminado       | Configuración del control de congestión de la ruta           |

## Detalles de la evaluación del rendimiento

${ ./bench/detail.md }
