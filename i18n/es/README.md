# Arquitectura de transferencia multipath multianal

`mpath` es una pila de protocolo de transferencia multipath independiente orientada a nodos multiplataforma con alta latencia, alta tasa de pérdida y capacidad computacional limitada; emplea el driver asíncrono unificado de completación/ready de `hio` y una piscina de búferes de copia cero, desacoplando la conexión del plano de control, el punch-through NAT, el envío/recepción multicanal y el control de congestión por flujo en una familia de crates enchufables.

## Fronteras de módulos y topología de dependencias

```mermaid
flowchart TD
  App["Aplicación superior o red virtual"] --> Boot["mpath-boot (punch-through dual-stack 4 canales, STUN, apertura simultánea de TCP y bootstrap de reutilización)"]
  Msync["msync (motor de sincronización incremental multipath y línea de comandos)"] --> Boot
  Bbb["bbb (terminal multipath para redes débiles multiplataforma, predicción local y reconexión imperceptible)"] --> Boot
  Bbb --> BbbTerm["bbb-term (análisis VT de máquina de estados pura, sincronización diferencial y predicción local)"]
  Boot --> Hio["mpath-hio (runtime de copia cero hio, portadores UDP/TCP y capa de ensamblaje)"]
  Boot --> Obfs["mpath-obfs (ofuscación de flujo basada en ihash y demux de sesión O(1))"]
  Boot --> Punch["mpath-punch (estrategias de punch-through dual-stack, DualStackProfile y coordinador)"]
  Boot --> PubIp["mpath-pubip (detección de IP pública dual-stack, DHT IPv6 de BT y escucha de red)"]
  Boot --> Ssh["mpath-ssh (canal de control SSHv2 nativo en hio)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (resolución DoH multifuente y filtrado antienvenenamiento)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (máquina de estados multipath sans-I/O)"]
  Hio --> Ctl["mpath-ctl (bootstrap de control y señalización unificada)"]
  Hio --> Punch
  Hio --> Link["mpath-link (direcciones de enlace y AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion y enumeración estática multiestrategia)"]

  Sim["mpath-sim (simulación discreta de red y relay de reutilización, publish=false)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Coordinación de la capa de control y flujo de punch-through

`mpath-ctl` solo depende de `mpath-codec` y `thiserror`, sin acoplamiento a clasificación NAT, estrategias de punch-through o plano de datos. Cada tipo de señalización se aísla en espacios de enrutamiento mediante un sobre de mensaje unificado `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }`:

- `0x0000..=0x00FF`: inicialización de sesión y negociación de metadatos multipath
- `0x0100..=0x01FF`: intercambio de perfiles de capacidad de punch-through y coordinación anticolisión entre ambos extremos
- `0x0200..=0x02FF`: señalización de punch-through cooperativo multipuerto UDP Cone
- `0x0300..=0x03FF`: señalización de predicción de puertos y barrido de frecuencia para NAT simétrico
- `0x0400..=0x04FF`: señalización de coordinación de apertura simultánea TCP
- `0x8000..=0xFFFF`: extensiones de control personalizadas para capas superiores

```mermaid
sequenceDiagram
  participant A as Nodo A (mpath-hio / simulación)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Nodo B

  A->>Ctl: Establecer canal de control (SSH stdio / relay / conexión directa)
  Ctl-->>B: Establecer canal de control bidireccional fiable
  Note over A,B: Ruta de respaldo lista, se puede establecer sesión sin espera a través de RelayLink

  par Fase 1: Intercambio de perfiles y adjudicación de roles (0x0100)
    A->>B: PunchProfile (NatType, direcciones candidatas, local_nonce)
    B->>A: PunchProfile (NatType, direcciones candidatas, remote_nonce)
  end
  Note over A,B: Si ambos inician punch-through simultáneamente, se rompe el empate de anticolisión sin estado según local_nonce > remote_nonce

  alt Se cumplen condiciones de conexión directa
    Note over A,B: Selección de estrategia según matriz NAT 9x9 (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: Señalización coordinada de temporización PunchStrategy::initiate
    B-->>A: Respuesta PunchStrategy::respond y enlazado del socket local
    A<-->B: Probes concurrentes sobre el mismo handle y verificación de PunchPacket
    Note over A,B: Transferencia sin cambio de fd de Vec<PunchedPath> a la agregación multipath de mpath-core
  else Bloqueo por muro simétrico o backoff por timeout de ruta
    Note over A,B: Entrada en backoff y protección por lista negra, se conserva RelayLink como vía de respaldo
  end
```

## Diseño asíncrono y de copia cero

- Transferencia de propiedad de completación: `AsyncLink<B: OwnedBuf>` devuelve la propiedad del búfer por el mismo camino mediante `send_to(dst, buf)` y `recv_from(buf)`; junto con `SlabPage` y `LocalSlabPool` logra cero asignaciones en heap en estado estacionario, habilita automáticamente el lote `UDP_SEGMENT` en Linux y opera de forma transparente en Windows y macOS.
- Desacoplamiento del plano de control y el plano de datos: `ControlBootstrap` y `ControlChannel` se limitan a la conexión de señalización inicial y la distribución de mensajes sin acoplamiento, adaptándose a SSH stdio, relay, transporte personalizado o bootstrap de conexión directa.
- Punch-through simétrico enchufable: `PunchStrategy<B, H>` encapsula de forma unificada el lado activo `initiate` y el lado pasivo `respond`; las estrategias Cone, Sym (incluye arreglo 84/25 de sockets de EasyTier y disparo de puertos LCG de ciclo completo) y apertura simultánea TCP se integran en `mpath-punch`; `DualStackProfile` compite en paralelo sobre cuatro canales independientes: IPv4 público, IPv6 público, IPv4 de overlay/red local (Tailscale / LAN) e IPv6 de overlay. El primer hit establece la sesión y los restantes se agregan en línea de forma dinámica mediante `HioMpPathAdder`; el MTU por ruta emplea detección diferenciada por familias IPv4 `1340->1472 B` e IPv6/overlay `1200->1452 B`, combinada con protección `dont_frag_ok`, acotación superior de `EMSGSIZE` con RTT cero y detección de black hole de flujo mixto para degradación y reprobe bajo demanda.
- Multipath asíncrono sin bloqueo y programador de congestión por flujo: cada ruta bloqueada se drena asincrónicamente mediante una tarea TX independiente, eliminando el head-of-line blocking en rutas lentas; `StreamClass` asigna `Highspeed` a flujos de alto throughput y on-demand (desacoplamiento de gradiente de latencia y pérdida aleatoria, desbloqueo adaptativo de reprobing con trTCM rate-limiter), y `Smooth` a flujos de sincronización en segundo plano; se complementa con programación de RTT heterogéneo ECF/BLEST para evitar que la mezcla de red pública y túneles de baja latencia desencadene reordenamiento bloqueante; las subrutas TCP que declaran `RELIABLE_STREAM` omiten la retransmisión a nivel de paquete y el control de congestión secundario.

## Selección de simulación de red y marco integrado

Comparación de las soluciones comunes de simulación de red en Rust:

| Solución                 | Mecanismo de funcionamiento                                                       | Nivel de aplicación                                     | Ajuste con `hio` y la máquina de estados de transferencia                                                                                      |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Reloj virtual determinista y colas componibles                                    | Pila UDP / QUIC                                         | Enfoque más cercano, pero sin adaptación nativa a `AsyncLink<OwnedBuf>` ni a la matriz NAT multipath                                           |
| `turmoil`                | Interceptor de `tokio::net` para inyectar latencia y pérdida                      | Servicios distribuidos Tokio                            | Acoplado a `tokio`, no aplicable a sans-I/O ni a `hio`                                                                                         |
| `madsim`                 | Sustituye el runtime de Tokio e interviene reloj y fuente aleatoria               | Pruebas deterministas de clúster Tokio                  | Fuertemente acoplado a `tokio`, introduce dependencia pesada del runtime                                                                       |
| `Linkem`                 | `netns` de Linux y NIC virtual del kernel `netem`                                 | Pruebas de estrés black-box de binarios reales en Linux | Requiere permisos root en Linux, no permite reprobar localmente en macOS a nivel de milisegundos                                               |
| [mpath-sim](./mpath-sim) | Reloj de eventos discretos determinista, `LinkProfile` y NAT virtual de 9 estados | Núcleo del protocolo, punch-through y driver `hio`      | Cero dependencias de runtime externas, reproduce en menos de 10 s pérdida WAN, token-bucket de ISP y punch-through NAT a nivel de milisegundos |

El paquete de simulación tiene `publish = false` en `Cargo.toml`; los problemas se reproducen y corrigen primero de forma offline en [mpath-sim](./mpath-sim) antes de realizar pruebas de red pública multihost.

## Inventario de módulos

El workspace contiene 17 paquetes de alta cohesión, con cero `Arc` / `Mutex` / variables atómicas habilitadas en su totalidad y control estático de `ihash` global:

### Capa de interfaces básicas y protocolo

- [mpath-codec](./mpath-codec): codificador/decodificador binario que define `Reader`, `Writer`, `Encode` y `Decode`.
- [mpath-link](./mpath-link): modelo de direcciones de enlace y bits de capacidad sin acoplamiento de runtime; define `AsyncLink<B: OwnedBuf>` asíncrono de copia cero.
- [mpath-ctl](./mpath-ctl): abstracción desacoplada de conexión del plano de control y canal de señalización; define `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` y `ControlMsg` por dominio.
- [mpath-doh](./mpath-doh): resolvedor DoH RFC 8484 multifuente basado en `hio`, con listas blancas de IP de bootstrap nacionales y extranjeras, carrera de cobertura y filtrado antienvenenamiento integrados.
- [mpath-nat](./mpath-nat): modelo `NatType` de 9 estados, codificación/descodificación STUN RFC 5389, `NatClassifier` y codificación/descodificación sin estado de NAT-PMP (RFC 6886) / PCP (RFC 6887).
- [mpath-pubip](./mpath-pubip): detección de IPv4 / IPv6 públicos dual-stack, extracción por carril de direcciones de overlay (Tailscale/WireGuard), DHT IPv6 Mainline de BT (BEP 32 / BEP 42) y cold start con espejos universitarios, escucha de eventos de desconexión multiplataforma y caché SPSC entre núcleos.
- [mpath-obfs](./mpath-obfs): admite cabecera de ofuscación `ihash` ultrarrápida (20 bytes) y AEAD de una pasada hardware `AES-128/256-GCM` / `AEGIS-128L` (32 bytes), combinado con demux de sesión `O(1)` y ventana deslizante de `2048` bits antireenvío.

### Capa de control de congestión, kernel, punch-through y runtime

- [mpath-cc](./mpath-cc): motor de control de congestión de enumeración estática multiestrategia (`Congestion` eleva el `CoreState` compartido, abarca estrategias `Highspeed`, `Smooth`, `Balanced`, `Fixed` y conmutación en caliente).
- [mpath-core](./mpath-core): máquina de estados multipath ARQ puramente sans-I/O; proporciona espacio de números de paquete independiente, rastreo en vuelo de longitud fija `FlightRing`, bitmap deslizante `RecvBitmap`, `SNACK` de 64 bits entre rutas, reducción de frecuencia `ACK_FREQUENCY`, retiro `SkipSeq`, bypass `RELIABLE_STREAM`, clonación de paquetes de cola micro-redundantes y ruta de recepción de copia cero `on_datagram_bytes`.
- [mpath-punch](./mpath-punch): coordinación y multiestrategia de punch-through concurrente dual-stack; integra `DualStackProfile`, `PunchCoordinator` y las estrategias Cone UDP (`0x0200`), barrido predictivo de NAT simétrico (`0x0300`) y apertura simultánea TCP (`0x0400`).
- [mpath-hio](./mpath-hio): runtime asíncrono de un solo núcleo con copia cero y portador de transferencia basado en `hio`; ofrece `SlabPage`, `LocalSlabPool`, envío/recepción por lotes con offload `UDP_SEGMENT` / `ECN_ECT0`, `MuxTimerWheel` de 4 niveles de bitmap, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` para agregación dinámica en caliente de rutas, recuperación de slots de rutas muertas y `MpShardHandle`.
- [mpath-boot](./mpath-boot): capa reutilizable de punch-through dual-stack de 4 canales, carrera UDP, apertura simultánea TCP, agregación en caliente y bootstrap de roaming; permite a herramientas superiores como `msync` y `bbb` conectarse directamente.
- [mpath-ssh](./mpath-ssh): canal de control SSHv2 asíncrono implementado de forma nativa sobre `hio`, capaz de transmitir `ControlMsg` a través de flujos estándar sin necesidad de derivar un proceso `ssh` externo.

### Terminales de aplicación, motor de sincronización y paquete de simulación

- [bbb-term](./bbb-term): máquina de estados de terminal sin dependencias de runtime (analizador VT, cálculo de diferencias en la cuadrícula Screen, renderizado incremental ANSI y motor de eco especulativo local).
- [bbb](./bbb): terminal interactiva multipath para redes débiles multiplataforma y herramienta de ejecución de comandos en una línea, que combina punch-through de todos los canales de `mpath-boot`, eco predictivo de `bbb-term` y reconexión automática imperceptible.
- [msync](./msync): motor de sincronización incremental multipath de alta velocidad basado en fragmentación FastCDC, comparación de resúmenes por rango, empuje incremental de RTT cero, `Rc<[ChunkMeta]>` y `ComputePool` SPSC por núcleo, paso adaptativo de `zstd`, bootstrap de control SSH, piscina multipuerto fija pseudoaleatoria del SO y concurrencia UDP/TCP desacoplada.
- [mpath-sim](./mpath-sim): paquete de simulación de red de eventos discretos determinista, token-bucket de ISP, relay de reutilización `ChannelData` `RelayLink`, NAT virtual de 9 estados e inyección de fallos de extremo a extremo y pruebas de punch-through NAT (`publish = false`).
