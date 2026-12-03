# Arquitectura de transmisión multipuxo e multicanal

`mpath` é unha pila de protocolos de transmisión multipuxo independente, dirixida a nós multiplataforma con alta latencia, alta perda de paquetes e capacidade de computación limitada; emprega o conduciu asíncrono unificado por completamento e listitude de `hio` xunto cun poa de buffers de copia cero, e desacopla a conexión do plano de control, o atranque de NAT, o envío e recepción multicanal e o control de conxestión por fluxo en familias de crate enchufables.

## Limites dos módulos e topoloxía de dependencias

```mermaid
flowchart TD
  App["Aplicacións de nivel superior ou redes virtuais"] --> Boot["mpath-boot (atranque de 4 canais en dúas pilas, STUN, apertura simultánea de TCP e arranque de reutilización)"]
  Msync["msync (motor de sincronización incremental multipuxo e liña de ordes)"] --> Boot
  Bbb["bbb (terminal multipuxo de rede débil multiplataforma, predición local e reconexión transparente)"] --> Boot
  Bbb --> BbbTerm["bbb-term (análise VT de máquina de estados pura, sincronización de diferenzas e predición local)"]
  Boot --> Hio["mpath-hio (tempo de execución de copia cero de hio, canais UDP/TCP e capa de ensamblaxe)"]
  Boot --> Obfs["mpath-obfs (ofuscación de fluxo baseada en ihash e desmultiplexión de sesión O(1))"]
  Boot --> Punch["mpath-punch (estratexias de atranque en dúas pilas, DualStackProfile e coordinador)"]
  Boot --> PubIp["mpath-pubip (detección de rede pública en dúas pilas, DHT IPv6 de BT e escuta de rede)"]
  Boot --> Ssh["mpath-ssh (canal de control SSHv2 nativo de hio)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (resolución DoH multifuente e filtrado antienvenenamento)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (máquina de estados multipuxo sans-I/O)"]
  Hio --> Ctl["mpath-ctl (arranque de control e sinalización unificada)"]
  Hio --> Punch
  Hio --> Link["mpath-link (endereces de enlace e AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion e enumeración estática multiestratexia)"]

  Sim["mpath-sim (simulación de rede discreta con publish=false e retransmisión por reutilización)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Coordinación da capa de control e proceso de atranque

`mpath-ctl` depende só de `mpath-codec` e `thiserror`, sen acoplamento coa clasificación de NAT, as estratexias de atranque nin o plano de datos. A sinalización de cada tipo illa o espazo de roteo mediante un sobre de mensaxe unificado `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }`:

- `0x0000..=0x00FF`: inicialización de sesión e negociación de metainformación multipuxo
- `0x0100..=0x01FF`: intercambio de perfís de capacidade de atranque e coordinación anticolisión de ambos os extremos
- `0x0200..=0x02FF`: sinalización de atranque cooperativo de múltiples portos de UDP Cone
- `0x0300..=0x03FF`: sinalización de predición de portos e barrido de frecuencia para NAT simétrico
- `0x0400..=0x04FF`: sinalización de coordinación de apertura simultánea de TCP
- `0x8000..=0xFFFF`: extensión de control personalizada do nivel superior

```mermaid
sequenceDiagram
  participant A as Nodo A (mpath-hio / simulación)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Nodo B

  A->>Ctl: Establecer canal de control (SSH stdio / retransmisión / conexión directa)
  Ctl-->>B: Establecer canal de control fiable bidireccional
  Note over A,B: Ruta de reserva lista; pódese establecer sesión con RelayLink sen esperas

  par Fase 1: intercambio de perfís e arbitraxe de papeis (0x0100)
    A->>B: PunchProfile (NatType, endereces candidatos, local_nonce)
    B->>A: PunchProfile (NatType, endereces candidatos, remote_nonce)
  end
  Note over A,B: Cando ambos inician o atranque simultaneamente, resólvese o empate anticolisión sen estado mediante local_nonce > remote_nonce

  alt Se cumpren as condicións de conexión directa
    Note over A,B: Selección de estratexia segundo a matriz NAT 9x9 (0x0200 Cone / 0x0300 Sim / 0x0400 Tcp)
    A->>B: Sinalización temporizada cooperativa de PunchStrategy::initiate
    B-->>A: Resposta de PunchStrategy::respond e asociación do soquete local
    A<-->B: Sondaxe concorrente no mesmo manipulo e verificación de PunchPacket
    Note over A,B: Traspaso sen cambio de fd de Vec<PunchedPath> á agregación multipuxo de mpath-core
  else Bloqueo por parede simétrica ou retroceso por tempo de espera da ruta
    Note over A,B: Entrar en retroceso e protección por lista negra, mantendo RelayLink como vía de reserva
  end
```

## Deseño asíncrono e de copia cero

- Pasaxe de propiedade por completamento: `AsyncLink<B: OwnedBuf>` devolve a propiedade do buffer polo mesmo camiño mediante `send_to(dst, buf)` e `recv_from(buf)`; xunto con `SlabPage` e `LocalSlabPool` logra cero asignacións en pila no réxime estacionario; en Linux actívase automaticamente o lotado `UDP_SEGMENT`, e en Windows e macOS funciona de xeito transparente.
- Desacoplamento do plano de control e do plano de datos: `ControlBootstrap` e `ControlChannel` só se ocupan da sinalización inicial de conexión e da distribución de mensaxes sen acoplamento, adaptándose a arranques por SSH stdio, retransmisión, transporte personalizado ou conexión directa.
- Atranque simétrico enchufable: `PunchStrategy<B, H>` encapsula de forma unificada o extremo activo `initiate` e o extremo pasivo `respond`; as estratexias de Cone, Sim (incluíndo o arranxamento de 84/25 soquetes de EasyTier e a inxección de portos LCG de ciclo completo) e a apertura simultánea de TCP integranse en `mpath-punch`; `DualStackProfile` compite de forma simultánea e concorrente en catro canais independentes: IPv4 de rede pública, IPv6 de rede pública, IPv4 de rede de cobertura/intranet (Tailscale / LAN) e IPv6 de rede de cobertura; a primeira ruta que acerta establece a sesión, e as restantes agréganse en liña por calor mediante `HioMpPathAdder`; o MTU da ruta emprega sondas diferenciadas por familia: `1340->1472 B` para IPv4 e `1200->1452 B` para IPv6/rede de cobertura, combinadas con protección `dont_frag_ok`, redución do limiar superior con `EMSGSIZE` sen RTT e detección de burato negro en fluxos mestos para reaxustar a sonda a demanda.
- Puxos multipuxo asíncronos sen bloqueos e axuste de conxestión por fluxo: cada ruta bloqueante é drenada asincrónicamente por unha tarefa TX independente, eliminando o bloqueo de cabeceira de cola nas rutas lentas; `StreamClass` asigna `Highspeed` (desacoplamento do gradiente de latencia e a perda aleatoria de paquetes, desbloqueo adaptativo de sondaxe por límite de velocidade trTCM) para fluxos de alto throughput e demanda, e `Smooth` para fluxos de sincronización en segundo plano; en conxunto cun axuste de RTT heteroxéneo ECF/BLEST para evitar que a mestura de rede pública e túnel de baixa latencia provoque bloqueos por reordenamento; as subrutras TCP que declaran `RELIABLE_STREAM` omiten a retransmisión a nivel de paquete e o control de conxestión secundario.

## Selección de simulación de rede e marco interno

Comparación dos plans comúns de simulación de rede en Rust:

| Plan                     | Mecanismo de funcionamento                                                             | Nivel de aplicación                                       | Adecuación con `hio` e a máquina de estados de transmisión                                                                                                                                                   |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Reloxo virtual determinista e colas componibís                                         | Pila de protocolos UDP / QUIC                             | A idea máis próxima, pero non se adapta de forma nativa a `AsyncLink<OwnedBuf>` nin á matriz NAT multipuxo                                                                                                   |
| `turmoil`                | Interceptación de `tokio::net` para inxectar latencia e perda de paquetes              | Servizos distribuídos de Tokio                            | Ligado a `tokio`, non aplicable a sans-I/O nin a `hio`                                                                                                                                                       |
| `madsim`                 | Substitución do tempo de execución de Tokio e secuestro do reloxo e da fonte aleatoria | Probas deterministas de clústeres Tokio                   | Forte ligazón a `tokio`, introduce un acoplamento pesado de tempo de execución                                                                                                                               |
| `Linkem`                 | `netns` de Linux e tarxeta virtual `netem` do núcleo                                   | Probacións de carga en negro de binarios reais en Linux   | Dependente de permisos root de Linux; non pode reproducirse a escala de milisegundos localmente en macOS                                                                                                     |
| [mpath-sim](./mpath-sim) | Reloxo de eventos discretos determinista, `LinkProfile` e NAT virtual de 9 estados     | Núcleo de protocolo, máquina de atranque e conduciu `hio` | Sen dependencias externas de tempo de execución; permite reproducir en menos de 10 s á escala de milisegundos a perda de paquetes WAN, o límite de velocidade por balde de fichas de ISP e o atranque de NAT |

O paquete de simulación está configurado con `publish = false` en `Cargo.toml`; os problemas reprodúcense e corrixen prioritariamente sen conexión en [mpath-sim](./mpath-sim), antes de realizar probas en rede pública con varios nodos.

## Lista de módulos

O espazo de traballo contén 17 paquetes de alta cohesión, con activación total de cero `Arc` / `Mutex` / variables atómicas e portón estático integral de `ihash`:

### Interfaces básicas e capa de protocolo

- [mpath-codec](./mpath-codec): codificador e decodificador binario; define `Reader`, `Writer`, `Encode` e `Decode`.
- [mpath-link](./mpath-link): modelo de endereces de enlace e bits de capacidade sen acoplamento de tempo de execución; define `AsyncLink<B: OwnedBuf>` asíncrono de copia cero.
- [mpath-ctl](./mpath-ctl): abstracción desacoplada de conexión do plano de control e canle de sinalización; define `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` e `ControlMsg` por dominio.
- [mpath-doh](./mpath-doh): resolutor DoH de RFC 8484 multifuente baseado en `hio`, cunha lista branca integrada de IPs de arranque nacionais e estranxeiras, carreira de cobertura e filtrado antienvenenamento.
- [mpath-nat](./mpath-nat): modelo `NatType` de 9 estados, codificación e decodificación STUN de RFC 5389, `NatClassifier` e codificación/decodificación sen estado de NAT-PMP (RFC 6886) / PCP (RFC 6887).
- [mpath-pubip](./mpath-pubip): detección de IPv4 / IPv6 de rede pública en dúas pilas, extracción diferenciada de endereces de rede de cobertura (Tailscale/WireGuard), arranque en frío de DHT Mainline IPv6 de BT (BEP 32 / BEP 42) e espellos de universidades, escuta multiplataforma de eventos de desconexión e memoria caché SPSC entre núcleos.
- [mpath-obfs](./mpath-obfs): compatible cun cabezal de ofuscación `ihash` ultrarrápida (20 bytes) e AEAD de pasada única en hardware `AES-128/256-GCM` / `AEGIS-128L` (32 bytes), en conxunto cunha desmultiplexión de sesión `O(1)` e unha fiestra deslizante de `2048` bits antirrepetición.

### Control de conxestión, núcleo, atranque e capa de tempo de execución

- [mpath-cc](./mpath-cc): motor de control de conxestión de enumeración estática multiestratexia (`Congestion` promove `CoreState` compartido, cubrindo as estratexias `Highspeed`, `Smooth`, `Balanced` e `Fixed` con cambio en liña).
- [mpath-core](./mpath-core): máquina de estados ARQ multipuxo puramente sans-I/O; fornece espazo independente de números de paquete, seguimento de en vilo anular de lonxitude fixa `FlightRing`, mapa de bits deslizante `RecvBitmap`, `SNACK` de 64 bits entre rutas, redución de frecuencia `ACK_FREQUENCY`, xubilación `SkipSeq`, contorna `RELIABLE_STREAM`, clonación microredundante de paquete final e ruta de recepción de copia cero `on_datagram_bytes`.
- [mpath-punch](./mpath-punch): coordinación de atranque concorrente en dúas pilas e implementación multiestratexia; inclúe `DualStackProfile` e `PunchCoordinator`, así como as estratexias de UDP Cone (`0x0200`), barrido de frecuencia predictivo de NAT simétrico (`0x0300`) e apertura simultánea de TCP (`0x0400`).
- [mpath-hio](./mpath-hio): tempo de execución asíncrono de copia cero dun só núcleo e canal de transmisión baseado en `hio`; fornece `SlabPage`, `LocalSlabPool`, envío e recepción por lotes con descarga de `UDP_SEGMENT` / `ECN_ECT0`, `MuxTimerWheel` de mapa de bits de 4 niveis, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` para adición dinámica en liña de rutas, recuperación de slot de rutas mortas e `MpShardHandle`.
- [mpath-boot](./mpath-boot): capa de arranque reutilizable de atranque de 4 canais en dúas pilas, carreira de UDP, apertura simultánea de TCP, agregación en liña e migración; permite que ferramentas de nivel superior como `msync` e `bbb` se poidan conectar directamente.
- [mpath-ssh](./mpath-ssh): canle de control SSHv2 asíncrona implementada de forma nativa sobre `hio`; permite transmitir `ControlMsg` mediante fluxos estándar sen haber que derivar un proceso externo `ssh`.

### Terminal de aplicacións, motor de sincronización e paquete de simulación

- [bbb-term](./bbb-term): máquina de estados de terminal sen dependencias de tempo de execución (analizador VT, cálculo de diferenzas da grella Screen, renderizado incremental ANSI e motor de eco especulativo local).
- [bbb](./bbb): terminal interactiva multipuxo de rede débil multiplataforma e utilidade de execución de ordes en liña única; combina o atranque de todos os canais de `mpath-boot`, o eco predictivo de `bbb-term` e a reconexión automática sen interrupcións.
- [msync](./msync): motor de sincronización incremental multipuxo de alta velocidade baseado na partición FastCDC, comparación de resúmens por rango, emisión incremental directa sen RTT, `Rc<[ChunkMeta]>` e `ComputePool` SPSC por núcleo, pasaxe adaptativo de `zstd`, arranque de control por SSH, poa de múltiples portos aleatorios fixos do sistema operativo e concorruncia desacoplada UDP/TCP.
- [mpath-sim](./mpath-sim): paquete de proba de simulación de rede de eventos discretos determinista, límite de velocidade por balde de fichas de ISP, retransmisión por reutilización de `ChannelData` mediante `RelayLink`, NAT virtual de 9 estados e inxección de avarías de extremo a extremo e probas de atranque de NAT (`publish = false`).
