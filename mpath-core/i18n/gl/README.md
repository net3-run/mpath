# Protocolo de transmisión fiable multipasaxe

`MpSession` é un autómata de estado de transmisión fiable multipasaxe sen I/O: o chamador envía os datagramas recibidos xunto co `Instant` e obteñen os datagramas pendentes de envío. O aperto de mans, os espazos de números de paquete independentes por pasaxe, a retransmisión selectiva entre pasaxes, a orquestración de fluxos e o control de conxestión complétanse no interior do autómata.

A mesma sesión pode escoller entre `Control` / `Highspeed` / `Smooth` como canais de envío por fluxo; cada pasaxe mantén dous canais de control de conxestión, de alta velocidade e suave; as pasaxes pódense engadir, retirar, tomar orixinalmente e reasociar, para múltiples interfaces de rede, itinerancia e conmutación por fallo.

O núcleo non depende dun tempo de execución asíncrono. O formato de fío reutiliza [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), o algoritmo de conxestión reutiliza [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), o motor asíncrono véxase en [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) e [hio](https://atomgit.com/net3/hio).

## Desempenho

${ ./bench/overview.md }

## Uso e interfaces

```rust
//! Demostra como se establecen dous extremos dunha `MpSession` sen tempo de execución nunha cola de bucle en memoria, e como se intercambian datos.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Obter os datagramas pendentes desta rolda, entregar paquete a paquete ao par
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

  // O servidor predefine o porto local, o cliente engade activamente a pasaxe do servidor
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Aperto de mans de ida e volta, ata que ambos os dous entran en Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Abrir un fluxo de alta velocidade ordenado, escribir e rematar
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Impulsar a reconstitución do par, obter o fragmento completo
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

`new(role, cfg, local_port_li, now)` crea a sesión; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` consultan o estado da conexión.

A entrada de datos é `on_datagram(path_id, &[u8], now)` e a de copia cero `on_datagram_bytes(path_id, Bytes, now)`, o valor devolto é o número de bytes consumidos. A saída de datos é `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, ou ben `poll_transmit_into` de `TxSink` para escribir orixinalmente na piscina de buffers do chamador. `next_timer(now)` devolve o seguinte momento en que se debe impulsar.

Interfaces de fluxo: `open_stream(class, ordered)` crea un fluxo, `queue_send` / `queue_send_or_return` escriben, `finish_stream` remata o envío, `poll_chunk` obtén `Chunk { stream, data, fin }`, `set_stream_class` permite cambiar orixinalmente o canal dun fluxo activo.

Os datagramas non fiables a nivel de sesión trátanse con `max_datagram_payload`, `queue_datagram` e `poll_datagram`.

### Xestión de pasaxes

`add_path` / `add_path_with_caps` / `add_path_with_meta` engaden unha pasaxe e devolven o número de pasaxe. `add_path_with_meta` escolla o MTU inicial e o límite de sonda segundo a familia de enderezos: IPv4 comeza en 1340 bytes cun límite de 1472, IPv6 comeza en 1200 bytes cun límite de 1452, as indicacións de tramo xigante poden chegar a 8972. Cando hai `MAY_FRAGMENT`, omítese a sonda ascendente; cando se soporta a non fragmentación, `on_path_emsgsize` afina o límite superior con cero RTT e logo sobe por pasos de pago e dete prematura. Cando os paquetes pequenos chegan ben pero os grandes pérdense continuamente, determínase un buraco negro e réxase a 1200 con recesións de 3, 8, 15, 30 segundos para re-sondar.

- `add_path_at` toma orixinalmente un slot retirado cunha nova liga, preservando o estado dos números de paquete da liña.
- `retire_path` / `retire_stale_path` retiran unha pasaxe designada ou unha sen resposta durante tempo, `free_path_slot_cnt` consulta os slots recuperables.
- `rebind_path` reasocia ao par tras un cambio de enderezo, `find_rebind_path` busca unha pasaxe reasociable.
- `on_path_lost` marca a pasaxe como perdida, `drain_path` pecha despois de esgotar os paquetes en tránsito.
- `register_peer_addr` / `is_known_peer` manteñen enderezos de par aceptables, `observed_addr` / `announce_observed_addr` manexan enderezos observados por NAT.

### Fluxos, conxestión e datagramas

`StreamClass` divídese en `Control` (señalización e directorio), `Highspeed` (lote en primeiro plano) e `Smooth` (fondo e baixa latencia); a orde de orquestración é `Control > Highspeed > Smooth`, e `Smooth` mantén un límite inferior contra a inanición. `set_congestion_mode(mode, now)` cambia o modo de `mpath-cc` para todas as pasaxes non fiables.

`PathState` ten `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live` determina se aínda pode soportar tráfico. `CloseReason` distingue peche normal, tempo, ocupado, erro de protocolo, rexeitamento, desaxuste de versión e desaxuste de sesión.

### Observación

`stats()` devolve `SessionStats`, que inclúe estado, número de sesión, número de pasaxes, número de pasaxes activas, xanela e bytes en tránsito, taxa de entrega e taxa de ritmo, `srtt` mínimo, demora de cola máxima, taxa de perda máis grave, número de paquetes retransmitidos, buffer de recepción e cola de envío.

`path_stat_into(&mut Vec<PathStat>)` enche unha instantánea por pasaxe, os campos inclúen `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` ofrecen consultas individuais.

### Formato de fío e FEC

O módulo `wire` exporta cabezas de 11 bytes, enmaces composibles, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` e `PacketKind`, entre outros tipos, permitindo construír ou comprobar paquetes de datos independentes da sesión.

O módulo `fec` exporta `FecEncoder`, `FecDecoder` e `FecParityFrame`, e ofrece codificación de erro en sentido anterior por grupos fóra da sesión; `fec_group_len` e `fec_parity_cnt` de `MpConfig` controlan a proporción predeterminada dentro da sesión.

### Configuración

| Campo                              | Valor predeterminado | Significado                                      |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472          | MTU inicial e límite                             |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB       | Xanela da sesión                                 |
| `path_max`                         | 32                   | Límite de pasaxes                                |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16            | Demora e confirmación con menor frecuencia       |
| `keepalive` / `idle_timeout`       | 15 s / 60 s          | Mantemento e tempo de inactividade               |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0                | Grupos FEC e número de paquetes de paridade      |
| `cc`                               | Predeterminado       | Configuración de control de conxestión da pasaxe |

## Detalle da proba de desempeño

${ ./bench/detail.md }
