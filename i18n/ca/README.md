# Arquitectura de transferència multipista i multisuport

`mpath` és un piló de protocol de transferència multipista autònom, dissenyat per a nodes multiplataforma de llarg retard, alta taxa de pèrdua de paquets i recursos computacionals limitats. Utilitza el motor asíncron unificat completatiu/preparat de `hio` i un pool de búfers de zero còpies, i desacopla l'encetament de control, la perforació NAT, l'enviament i rebuda multisuport i el control d'aturament per flux en una família de crates connectors.

## Fronteres de mòduls i topologia de dependències

```mermaid
flowchart TD
  App["Aplicacions superiors o xarxes virtuals"] --> Boot["mpath-boot (perforació de 4 canals en doble pila, STUN, obertura i reutilització simultànies de TCP)"]
  Msync["msync (motor de sincronització incremental multipista i interfície de línia d'ordres)"] --> Boot
  Bbb["bbb (terminal multipista de xarxes febles multiplataforma, predicció local i reconnexió imperceptible)"] --> Boot
  Bbb --> BbbTerm["bbb-term (màquina d'estats pura per a VT, sincronització diferencial i predicció local)"]
  Boot --> Hio["mpath-hio (temps d'execució de zero còpies hio, suports UDP/TCP i capa d'assegament)"]
  Boot --> Obfs["mpath-obfs (confusió de fluxos basada en ihash i desmultiplexació de sessió O(1))"]
  Boot --> Punch["mpath-punch (estratègies de perforació en doble pila, DualStackProfile i coordinador)"]
  Boot --> PubIp["mpath-pubip (detecció d'IP públic en doble pila, DHT IPv6 de BT i monitorització de xarxa)"]
  Boot --> Ssh["mpath-ssh (canal de control SSHv2 natiu de hio)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (resolució DoH multifuent i filtratge contra enverinament)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (màquina d'estats multipista sans-I/O)"]
  Hio --> Ctl["mpath-ctl (encetament de control i senyalització unificada)"]
  Hio --> Punch
  Hio --> Link["mpath-link (adreces de llautada i AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion i enumeració estàtica multipolítica)"]

  Sim["mpath-sim (simulació de xarxa discreta amb publish=false i relé reutilitzable)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Coordinació de la capa de control i flux de perforació

`mpath-ctl` només depèn de `mpath-codec` i `thiserror`, sense cap acoblament amb la classificació NAT, les estratègies de perforació ni la capa de dades. La senyalització es canalitza mitjançant el sobre de missatge unificat `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` per aïllar l'espai de routing:

- `0x0000..=0x00FF`: Inici de sessió i negociació de metadades multipista
- `0x0100..=0x01FF`: Intercanvi de perfils de capacitat de perforació i coordinació anticol·lisi bidireccional
- `0x0200..=0x02FF`: Senyalització de perforació coordinada multiport Cone UDP
- `0x0300..=0x03FF`: Senyalització de predicció de port NAT simètric i perforació per barrat de freqüència
- `0x0400..=0x04FF`: Senyalització de coordinació d'obertura simultània de TCP
- `0x8000..=0xFFFF`: Extensions de control pròpies de la capa superior

```mermaid
sequenceDiagram
  participant A as Nodeu A (mpath-hio / simulació)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Nodeu B

  A->>Ctl: Establir canal de control (SSH stdio / relé / connexió directa)
  Ctl-->>B: Establir canal de control bidireccional fiable
  Note over A,B: Ruta de reserva llesta; es pot iniciar sessió amb RelayLink sense espera

  par Fase 1: Intercanvi de perfils i arbitratge de rols (0x0100)
    A->>B: PunchProfile (NatType, adreces candidates, local_nonce)
    B->>A: PunchProfile (NatType, adreces candidates, remote_nonce)
  end
  Note over A,B: Quan ambdós nodes inicieu perforació simultània, es trenca l'empat de col·lisi per local_nonce > remote_nonce de manera sense estat

  alt Les condicions de connexió directa s'assoleixen
    Note over A,B: Selecció d'estratègia segons la matriu NAT 9x9 (0x0200 Cone / 0x0300 Sim / 0x0400 Tcp)
    A->>B: Senyalització temporitzada coordinada de PunchStrategy::initiate
    B-->>A: PunchStrategy::respond respon i vincula el socket local
    A<-->B: Detecció concurrent en el mateix mànec i validació de PunchPacket
    Note over A,B: Transferència de Vec<PunchedPath> a l'agregació multipista de mpath-core sense canvi de fd
  else Bloqueig per paret simètrica o retror per temps d'espera de la ruta
    Note over A,B: Activació del retror i la protecció per llista negra; es manté la ruta de reserva RelayLink
  end
```

## Disseny asíncron i de zero còpies

- Transferència d'apoderament per completació: `AsyncLink<B: OwnedBuf>` retorna la propietat del búfer pel mateix camí mitjançant `send_to(dst, buf)` i `recv_from(buf)`; en combinació amb `SlabPage` i `LocalSlabPool`, aconsegueix zero assignacions de pilota en estat estacionari. A Linux s'activa automàticament l'enviament per lot de `UDP_SEGMENT`, i a Windows i macOS funciona de manera transparent.
- Desacoblament entre la capa de control i la capa de dades: `ControlBootstrap` i `ControlChannel` només gestionen l'encetament de senyalització inicial i la distribució de missatges sense acoblament, i s'adapten a SSH stdio, relé, transferència personalitzada o encetament de connexió directa.
- Perforació simètrica connectora: `PunchStrategy<B, H>` encapsula de manera unificada el costat actiu `initiate` i el passiu `respond`. Les estratègies Cone, Sim (inclòs el matriu de sòcols 84/25 d'EasyTier i la injecció de ports LCG de cicle complet) i l'obertura simultània de TCP s'integren totes a `mpath-punch`; `DualStackProfile` competeix simultàniament en quatre canals independents: IP públic IPv4, IP públic IPv6, IPv4 de xarxa de superposició/xarxa interna (Tailscale / LAN) i IPv6 de xarxa de superposició. El primer canal que connecta inicia la sessió, i la resta es fusionen en calent en línia mitjançant `HioMpPathAdder`. El MTU de la ruta utilitza la família de detecció d'IPv4 `1340->1472 B` i d'IPv6/superposició `1200->1452 B`, combinada amb la protecció de `dont_frag_ok`, la reducció del límit superior sense RTT per `EMSGSIZE` i la detecció de neguits en fluxos mixtos per a la redetecció amb degradació sota demanda.
- Multipista asíncrona sense bloqueig i programació d'aturament per flux: cada ruta de bloqueig es buida de manera asíncrona per una tasca TX independent, eliminant el bloqueig de cap de cua de les rutes lentes. `StreamClass` assigna `Highspeed` (desacoblament del gradient de latència i la pèrdua de paquets aleatòria, desbloqueig adaptatiu de l'aturament per trTCM) als fluxos d'alt rendiment i en streaming, i `Smooth` als fluxos de sincronització en segon pla, amb programació RTT heterogeni ECF/BLEST per evitar el bloqueig per reordenació en el trànsit mixt d'IP públic i túnels de baixa latència. Les subrutes TCP que declaren `RELIABLE_STREAM` ometen la retransmissió per paquet i el segon control d'aturament.

## Selecció de simulació de xarxa i marc intern

Comparació dels mètodes habituals de simulació de xarxa en Rust:

| Mètode                   | Mecanisme d'execució                                                                          | Capa d'aplicació                                       | Adegüació amb `hio` i la màquina d'estats de transferència                                                                                                                                             |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Rellotge virtual determinista i files combinables                                             | Pilots de protocol UDP / QUIC                          | El més proper en enfocament, però no s'adapta nativament a `AsyncLink<OwnedBuf>` ni a la matriu NAT multipista                                                                                         |
| `turmoil`                | Intercepció de `tokio::net` per injectar retards i pèrdues                                    | Serveis distribuïts Tokio                              | Vinculat a `tokio`; no aplicable a sans-I/O ni a `hio`                                                                                                                                                 |
| `madsim`                 | Substitució del temps d'execució de Tokio i intercepció del rellotge i la font d'aleatorietat | Proves deterministes d'clusters Tokio                  | Fortament vinculat a `tokio`; introdueix un fort acoblament de temps d'execució                                                                                                                        |
| `Linkem`                 | `netns` de Linux i targetes de xarxa virtuals del nucli `netem`                               | Proves de càrrega en negre de binaris reals a Linux    | Depèn de permisos root de Linux; no es pot reproduir localment a macOS amb precisió de mil·lissegons                                                                                                   |
| [mpath-sim](./mpath-sim) | Rellotge d'esdeveniments discrets determinista, `LinkProfile` i NAT virtual de 9 estats       | Nucli de protocol, màquina de perforació i motor `hio` | Sense dependències externes de temps d'execució; permet reproduir en 10 s amb precisió de mil·lissegons pèrdues de paquets en WAN, límits de velocitat per cubilera de tokens del ISP i perforació NAT |

El paquet de simulació té `publish = false` al `Cargo.toml`; els problemes es reproduïxen i corregeixen primer en mode fora de línia a [mpath-sim](./mpath-sim) abans de fer proves reals en IP públic amb múltiples màquines.

## Llista de mòduls

L'àrea de treball inclou 17 paquets altament coherents, amb activació total de zero `Arc` / `Mutex` / variables atòmiques i portella estàtica total d'`ihash`:

### Capa d'interfícies bàsiques i protocols

- [mpath-codec](./mpath-codec): Codificador i decodificador binari; defineix `Reader`, `Writer`, `Encode` i `Decode`.
- [mpath-link](./mpath-link): Model d'adreces de llautada i bits de capacitat sense acoblament de temps d'execució; defineix `AsyncLink<B: OwnedBuf>` asíncron de zero còpies.
- [mpath-ctl](./mpath-ctl): Abstracció de canal de senyalització i encetament de control desacoblats; defineix `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` i `ControlMsg` per dominis.
- [mpath-doh](./mpath-doh): Resolució DoH RFC 8484 multifuent basada en `hio`, amb llista blanca integrada d'IP d'encetament (internacional i domèstic), carrera amb cobertura i filtratge contra enverinament.
- [mpath-nat](./mpath-nat): Model `NatType` de 9 estats, codificació i decodificació STUN RFC 5389, `NatClassifier` i codificació/decodificació sense estat de NAT-PMP (RFC 6886) / PCP (RFC 6887).
- [mpath-pubip](./mpath-pubip): Detecció d'IP públic IPv4 / IPv6 en doble pila, extracció per vies separades d'adreces de xarxes de superposició (Tailscale/WireGuard), DHT Mainline IPv6 de BT (BEP 32 / BEP 42) amb inici fred per espellets universitaris, monitorització d'esdeveniments de desconnexió multiplataforma i memòria cau SPSC entre nuclis.
- [mpath-obfs](./mpath-obfs): Compatible amb capçalera de confusió `ihash` d'alt rendiment (20 bytes) i AEAD de passeu únic per maquinari `AES-128/256-GCM` / `AEGIS-128L` (32 bytes), combinat amb desmultiplexació de sessió `O(1)` i finestra llissdera de `2048` bits contra reemissions.

### Capa de control d'aturament, nucli, perforació i temps d'execució

- [mpath-cc](./mpath-cc): Motor de control d'aturament multipolítica per enumeració estàtica (`Congestion` fa pujar l'`CoreState` compartit, incloent les estratègies `Highspeed`, `Smooth`, `Balanced` i `Fixed`, amb commutació en calent).
- [mpath-core](./mpath-core): Màquina d'estats ARQ multipista sans-I/O pura; proporciona un espai de numeració de paquets independent, seguiment en vol de longitud fixa amb `FlightRing`, mapa de bits llisseder `RecvBitmap`, `SNACK` de 64 bits entre rutes, reducció de freqüència d'`ACK_FREQUENCY`, jubilació de `SkipSeq`, circuit derivat de `RELIABLE_STREAM`, clonat de paquets finals de microredundància i ruta de rebuda de zero còpies amb `on_datagram_bytes`.
- [mpath-punch](./mpath-punch): Coordinació de perforació concurrent en doble pila i implementació multipolítica, amb `DualStackProfile` i `PunchCoordinator` integrats, i estratègies de Cone UDP (`0x0200`), predicció i barrat de freqüència de NAT simètric (`0x0300`) i obertura simultània de TCP (`0x0400`).
- [mpath-hio](./mpath-hio): Temps d'execució asíncron de zero còpies per a un sol nucli basat en `hio` i suports de transferència; ofereix `SlabPage`, `LocalSlabPool`, enviament i rebuda per lot amb descàrrega de `UDP_SEGMENT` / `ECN_ECT0`, `MuxTimerWheel` de mapa de bits de 4 nivells, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` per a afegir rutes en calent de forma dinàmica, recuperació de llocs de rutes mortes i `MpShardHandle`.
- [mpath-boot](./mpath-boot): Capa d'encetament reutilitzable de perforació de 4 canals en doble pila, carrera UDP, obertura simultània de TCP, agregació en calent i roaming; disponible per a l'accés directe de eines superiors com `msync` i `bbb`.
- [mpath-ssh](./mpath-ssh): Canal de control SSHv2 asíncron implementat de forma nativa sobre `hio`; transmet `ControlMsg` per fluxos estàndard sense necessitat de generar un procés extern `ssh`.

### Terminal d'aplicació, motor de sincronització i paquet de simulació

- [bbb-term](./bbb-term): Màquina d'estats de terminal sense dependències de temps d'execució (analitzador VT, càlcul de diferències de la graella Screen, renderització incremental ANSI i motor d'eco especulatiu local).
- [bbb](./bbb): Terminal interactiva multipista de xarxes febles multiplataforma i eina d'execució d'ordres d'una línia; combina la perforació de tots els canals de `mpath-boot`, l'eco predictiu de `bbb-term` i la reconnexió automàtica imperceptible.
- [msync](./msync): Motor de sincronització incremental multipista d'alt rendiment basat en particionament FastCDC, comparació de resums per rangs, enviament incremental directe amb zero RTT, `Rc<[ChunkMeta]>` i `ComputePool` SPSC per nucli, passthrough adaptatiu de `zstd`, encetament de control per SSH, pool de ports múltiples fixos aleatoris del sistema operatiu i concurrencia desacoblada UDP/TCP.
- [mpath-sim](./mpath-sim): Paquet de simulació de xarxa per esdeveniments discrets deterministes, límit de velocitat per cubilera de tokens del ISP, relé reutilitzable `RelayLink` per a `ChannelData`, NAT virtual de 9 estats i injecció de falles de punta a punta i proves de perforació NAT (`publish = false`).
