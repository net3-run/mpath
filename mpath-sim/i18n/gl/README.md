# Simulador de redes deterministas e NAT

`mpath-sim` permite executar protocolos multipath en memoria pura: un reloxo virtual avanza eventos discretos, unha pasarela NAT de 9 estados determina as asignacións e os filtros, e as ligazóns aplican atrasos, perdas de paquetes e limitacións de ancho de banda segundo a configuración. Así, o mesmo código pode completar en milisegundos escenarios WAN de varios minutos, con resultados reproducibles.

Non se vincula a interfaces de rede reais nin depende de tempos de execución asíncronos. A través de `SimWorld` expón nodos, sockets, ligazóns e anfitrións para perforación, permitindo que as probas unitarias e de regresión os controlen directamente.

## Uso e interfaces

```rust
//! Demostra completar un intercambio de man nunha rede virtual determinista e transmitir un fluxo.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Unha semente fixa fai que as perdas, a xigal e a temporización sexan totalmente reproducibles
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

  // Vincula un socket virtual e obtén o enderezo público do servidor
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Avanza 2 ms de tempo virtual en cada paso ata que ambos os extremos completen o intercambio de man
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

  // Envía un fluxo, léeno no extremo oposto e remata finalmente con FIN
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
  println!("Tempo virtual {:?} recibidos {} bytes", world.elapsed(), got.len());
  Ok(())
}
```

O código completo está en [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` crea un manexo do mundo que se pode clonar; a mesma semente e secuencia de operacións producen os mesmos resultados.

- `add_node` / `add_node_with_nat`: engade un nodo e o seu comportamento NAT, e devolve o ID do nodo.
- `bind_socket` / `bind_socket_with_mtu`: vincula un socket UDP ou TCP virtual nun nodo.
- `node_pub_addr`: obtén o enderezo público dun nodo tras a asignación NAT.
- `set_node_profile` / `set_socket_profile`: substitúe os parámetros da ligazón.
- `set_blackout` / `set_socket_blackout`: simula unha interrupción da ligazón.
- `rebind_nat`: fai que un nodo cambie de IP pública, permitindo simular escenarios de roaming.
- `node_stat`: lê os contadores acumulados de envío e recepción, perdas de paquetes e ECN.
- `now` / `elapsed` / `advance_by` / `step`: avanza o tempo virtual.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: captura paquetes e rexistra a traxectoria dos encabezados de cada un.

### `LinkProfile`

Describe as características físicas e operativas dunha ligazón unidireccional; os valores predeterminados corresponden a unha ligazón limpa con 20 ms de atraso:

- `prop_delay`, `jitter`: atraso de propagación e xigal uniforme.
- `bw_bps`, `queue_byte_cap`: ancho de banda do cuello de botella DropTail e límite da cola.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: cubo de xetonas dunha ou dúas taxas, capaz de descartar paquetes ou marcar ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: perdas independentes e perdas en ráfagas mediante o modelo Gilbert-Elliott.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: reordenación e picos de atraso de cola pesada.
- `ack_compress_span`: combina pequenos ACK.
- `blackout`, `block_udp`, `mtu`: interrupción da ligazón, bloqueo exclusivo de UDP e agujero negro de MTU da ruta.
- `codel_target`, `codel_interval`, `codel_ecn`: xestión activa de colas mediante CoDel.
- `tcp_rto`: tempo de espera para retransmitir un segmento TCP fiable tras a súa perda.

`SimLinkStat` resume os bytes e paquetes enviados e recibidos en cada dirección, así como as causas de perda —aleatorias, de cola, de cubo de xetonas, NAT, MTU, CoDel, agujeros negros, etc.—, as marcas ECN e o número de retransmisións TCP.

### `SimNat`

`SimNat` é unha pasarela de estado real que enruta segundo o `NatType`: mantén mapeos independentes do extremo para NAT cónicas, asigna portas segundo a tupla de destino para NAT simétricas e aplica, respectivamente, filtros de entrada independentes do extremo, dependentes do enderezo e dependentes da porta. `with_port_range` pode reducir ou ampliar o espazo de portas mapeadas para crear escenarios de simetría estrita.

### Control de sesións

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: avanza o envío, a recepción e os temporizadores dun par de sesións.
- `drive_flow_li(world, flow_li, step)`: avanza simultaneamente varios grupos de `SimFlow` que comparten o mesmo nodo de cuello de botella.
- `run_pair(world, future_a, future_b, max_sim_dur)`: consulta de forma concurrente dous future no tempo virtual, axeitado para procesos asíncronos como a perforación.

### Perforación e retransmisión

`world.host(node_id)` devolve un `SimPunchHost` que implementa `mpath_punch::PunchHost`, permitindo executar estratexias reais de perforación sobre nodos simulados. `SimControlPair::new(world, ep_a, ep_b, one_way)` xera un par de canles de control con atraso de propagación, implementando ao mesmo tempo `ControlChannel` e `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` engade un encabezado de 4 bytes `ChannelData` a calquera ligazón e multiplexa o tráfico de retransmisión segundo a canle; `RelayQueue::push_drop_oldest` e `PushOutcome` proporcionan unha cola de tamaño limitado e unha estratexia de descarte, mentres que `ChannelDataHdr` se encarga de codificar e decodificar o encabezado.

### Captura de paquetes e traxectorias

`PcapWriter` pode escribir en formato libpcap para inspeccionar os datos con Wireshark; `SimPacketTrace` rexistra o nodo, o tipo de paquete, o número de secuencia e a lonxitude de cada paquete enviado, o que permite verificar a sobrecarga e a proporción de FEC.

### Crates relacionados

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：Sesión sans-I/O sometida a probas.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Abstracción de enlaces e búferes.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：Definicións dos tipos de NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Execución da estratexia de perforación nun anfitrión simulado.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Implementación da mesma sesión nun tempo de execución real.
