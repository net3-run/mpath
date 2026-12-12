# Simulador de redes deterministas y NAT

`mpath-sim` permite ejecutar protocolos multipath en memoria pura: un reloj virtual avanza eventos discretos, una puerta de enlace NAT de 9 estados decide los mapeos y los filtros, y los enlaces aplican retardo, pérdida de paquetes y limitación de ancho de banda según la configuración. Con el mismo código se pueden ejecutar en milisegundos escenarios WAN de minutos, con resultados reproducibles.

No se vincula a ninguna tarjeta de red real ni depende de un entorno de ejecución asíncrono. A través de `SimWorld` expone nodos, sockets, enlaces y hosts de punch para que las pruebas unitarias y los casos de regresión los controlen directamente.

## Uso e interfaces

```rust
//! ! Demuestra completar un handshake y transmitir un flujo en una red virtual determinista.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Una semilla fija hace que la pérdida de paquetes, la variación de retardo y la sincronización sean totalmente reproducibles
  let world = SimWorld::new(0x2026_1201);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(40),
    ..Default::default()
  };
  let cli_node = world.add_node(NatType::FullCone, Ipv4Addr::new(198, 51, 100, 1), profile);
  let srv_node = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 2),
    profile,
  );

  // Vincula un socket virtual y obtiene la dirección pública del servidor
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Avanza 2 ms de tiempo virtual cada vez, hasta que ambos extremos completen el handshake
  let step = Duration::from_millis(2);
  while !cli.is_active() || !srv.is_active() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("handshake timeout").into());
    }
  }

  // Envía un flujo, lo lee en el extremo opuesto y finalmente lo termina con FIN
  let stream = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(stream, Bytes::from_static(b"hello mpath-sim"))?;
  cli.finish_stream(stream)?;

  let mut got = Vec::new();
  while got.is_empty() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    while let Some(chunk) = srv.poll_chunk() {
      got.extend_from_slice(&chunk.data);
    }
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("transfer timeout").into());
    }
  }
  println!("Tiempo virtual {:?} recibidos {} bytes", world.elapsed(), got.len());
  Ok(())
}
```

El código completo está en [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` crea un manejador del mundo que se puede clonar; con la misma semilla y la misma secuencia de operaciones se obtienen los mismos resultados.

- `add_node` / `add_node_with_nat`: añade un nodo y su comportamiento NAT, y devuelve el ID del nodo.
- `bind_socket` / `bind_socket_with_mtu`: vincula un socket UDP o TCP virtual en un nodo.
- `node_pub_addr`: obtiene la dirección pública de un nodo tras el mapeo NAT.
- `set_node_profile` / `set_socket_profile`: sustituye los parámetros del enlace.
- `set_blackout` / `set_socket_blackout`: simula una interrupción del enlace.
- `rebind_nat`: hace que un nodo cambie de IP pública, lo que permite simular escenarios de roaming.
- `node_stat`: lee los contadores acumulados de envío y recepción, pérdida de paquetes y ECN.
- `now` / `elapsed` / `advance_by` / `step`: avanza el tiempo virtual.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: captura de paquetes y trazado de encabezados por paquete.

### `LinkProfile`

Describe las características físicas y del operador de un enlace unidireccional; los valores predeterminados corresponden a un enlace limpio con 20 ms de retardo:

- `prop_delay`, `jitter`: retardo de propagación y variación uniforme.
- `bw_bps`, `queue_byte_cap`: ancho de banda del cuello de botella DropTail y límite de la cola.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: contenedor de tokens de una o dos velocidades, con posibilidad de descartar paquetes o marcar ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: pérdida de paquetes independiente y pérdida por ráfagas mediante el modelo Gilbert-Elliott.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: reordenamiento y picos de retardo de cola pesada.
- `ack_compress_span`: comprime ACK pequeños.
- `blackout`, `block_udp`, `mtu`: interrupción del enlace, bloqueo exclusivo de UDP y agujero negro de MTU de ruta.
- `codel_target`, `codel_interval`, `codel_ecn`: gestión activa de colas mediante CoDel.
- `tcp_rto`: tiempo de espera para retransmitir un segmento TCP fiable tras su pérdida.

`SimLinkStat` resume los bytes y paquetes enviados y recibidos en cada dirección, así como las causas de pérdida —aleatoria, de cola, de contenedor de tokens, NAT, MTU, CoDel y agujero negro—, las marcas ECN y el número de retransmisiones TCP.

### `SimNat`

`SimNat` es una puerta de enlace con estado real que enruta según `NatType`: para NAT cónicas mantiene mapeos independientes del extremo, mientras que para NAT simétricas asigna puertos según la tupla de destino, e implementa, respectivamente, filtros de entrada independientes del extremo, basados en la dirección y basados en el puerto. `with_port_range` puede reducir o ampliar el espacio de puertos de mapeo para crear escenarios de simetría estricta.

### Control de sesiones

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: avanza el envío, la recepción y los temporizadores de un par de sesiones.
- `drive_flow_li(world, flow_li, step)`: avanza simultáneamente varios grupos de `SimFlow` que comparten el mismo nodo de cuello de botella.
- `run_pair(world, future_a, future_b, max_sim_dur)`: consulta de forma concurrente dos futures en el tiempo virtual, lo que resulta adecuado para procesos asíncronos como el punch.

### Punch y retransmisión

`world.host(node_id)` devuelve un `SimPunchHost` que implementa `mpath_punch::PunchHost`, lo que permite ejecutar estrategias reales de punch en nodos simulados. `SimControlPair::new(world, ep_a, ep_b, one_way)` genera un par de canales de control con retardo de propagación, e implementa tanto `ControlChannel` como `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` añade un encabezado de 4 bytes `ChannelData` a cualquier enlace y multiplexa el tráfico de retransmisión según el canal; `RelayQueue::push_drop_oldest` y `PushOutcome` proporcionan una cola de tamaño limitado y una política de descarte, mientras que `ChannelDataHdr` se encarga de codificar y decodificar el encabezado.

### Captura de paquetes y trazado

`PcapWriter` puede escribir en formato libpcap para examinarlo con Wireshark; `SimPacketTrace` registra el nodo, el tipo de paquete, el número de secuencia y la longitud de cada paquete enviado, lo que permite verificar la sobrecarga y la proporción de FEC.

### Crates relacionados

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): La sesión sans-I/O bajo prueba.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Abstracción de enlace y búfer.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): Definiciones de tipos NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): Ejecución de estrategias de hole punching en un host simulado.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): Implementación de la misma sesión en un runtime real.
