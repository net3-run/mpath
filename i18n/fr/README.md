# Architecture de transport multichemin et multi-support

`mpath` est une pile de protocoles de transport multichemin indépendante, destinée aux nœuds multiplateformes à forte latence, à taux de perte de paquets élevé et à faible puissance de calcul. Elle s’appuie sur le pilote asynchrone unifié de `hio`, compatible avec les modèles par achèvement et par disponibilité, ainsi que sur un pool de tampons sans copie, et découple l’établissement des connexions du plan de contrôle, le perçage de trous pour la traversée des NAT, l’émission et la réception multi-supports ainsi que le contrôle de congestion par flux en une famille de crates enfichables.

## Frontières des modules et topologie des dépendances

```mermaid
flowchart TD
  App["Application de niveau supérieur ou réseau virtuel"] --> Boot["mpath-boot (perçage de trous sur 4 canaux double pile, STUN, ouverture TCP simultanée et amorçage de la réutilisation)"]
  Msync["msync (moteur de synchronisation incrémentielle multichemin et interface en ligne de commande)"] --> Boot
  Bbb["bbb (terminal multiplateforme multichemin pour réseaux dégradés, prédiction locale et reconnexion transparente)"] --> Boot
  Bbb --> BbbTerm["bbb-term (machine à états pure pour l’analyse VT, la synchronisation différentielle et la prédiction locale)"]
  Boot --> Hio["mpath-hio (environnement d’exécution hio sans copie, supports UDP/TCP et couche d’assemblage)"]
  Boot --> Obfs["mpath-obfs (obfuscation de flux basée sur ihash et démultiplexage de session en O(1))"]
  Boot --> Punch["mpath-punch (stratégies de perçage double pile, DualStackProfile et coordinateur)"]
  Boot --> PubIp["mpath-pubip (détection des adresses publiques double pile, DHT IPv6 BT et surveillance du réseau)"]
  Boot --> Ssh["mpath-ssh (canal de contrôle SSHv2 natif hio)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (résolution DoH multisource et filtrage contre l’empoisonnement)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (machine à états multichemin sans E/S)"]
  Hio --> Ctl["mpath-ctl (amorçage du contrôle et signalisation unifiée)"]
  Hio --> Punch
  Hio --> Link["mpath-link (adresses de liaison et AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion et énumération statique multistratégie)"]

  Sim["mpath-sim (simulation réseau à événements discrets avec publish=false et relais multiplexé)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Coordination de la couche de contrôle et processus de perçage de trous

`mpath-ctl` ne dépend que de `mpath-codec` et de `thiserror`, et n’est couplé ni à la classification NAT, ni aux stratégies de perçage de trous, ni au plan de données. Les différents types de signalisation isolent leurs espaces de routage au moyen de l’enveloppe de message unifiée `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` :

- `0x0000..=0x00FF` : initialisation de session et négociation des métadonnées multip chemin
- `0x0100..=0x01FF` : échange de profils de capacités de perçage et coordination anticollision entre les deux extrémités
- `0x0200..=0x02FF` : signalisation de perçage UDP Cone coordonné multiport
- `0x0300..=0x03FF` : signalisation de prédiction des ports NAT symétriques et de perçage par balayage
- `0x0400..=0x04FF` : signalisation de coordination de l’ouverture TCP simultanée
- `0x8000..=0xFFFF` : extensions de contrôle personnalisées pour les services de niveau supérieur

```mermaid
sequenceDiagram
  participant A as Nœud A (mpath-hio / simulation)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Nœud B

  A->>Ctl: Établissement du canal de contrôle (SSH stdio / relais / connexion directe)
  Ctl-->>B: Établissement d’un canal de contrôle fiable bidirectionnel
  Note over A,B: Chemin de secours prêt ; la session peut être établie sans attente via RelayLink

  par Phase 1 : échange de profils et arbitrage des rôles (0x0100)
    A->>B: PunchProfile (NatType, adresses candidates, local_nonce)
    B->>A: PunchProfile (NatType, adresses candidates, remote_nonce)
  end
  Note over A,B: En cas de perçage lancé simultanément par les deux parties, la règle local_nonce > remote_nonce résout sans état le blocage dû à la prévention des collisions

  alt Conditions de connexion directe remplies
    Note over A,B: Stratégie sélectionnée selon la matrice NAT 9x9 (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: Signalisation coordonnée de minutage PunchStrategy::initiate
    B-->>A: Réponse PunchStrategy::respond et liaison du socket local
    A<-->B: Sondes concurrentes sur le même descripteur et validation des PunchPacket
    Note over A,B: Transfert de Vec<PunchedPath> à l’agrégation multichemin de mpath-core sans changement de fd
  else Blocage par NAT symétrique ou backoff après expiration du délai d’un chemin
    Note over A,B: Entrée en backoff et protection par liste noire, avec conservation de RelayLink comme chemin de secours
  end
```

## Conception asynchrone et sans copie

- Transfert de propriété par achèvement : `AsyncLink<B: OwnedBuf>` restitue la propriété des tampons par le même chemin au moyen de `send_to(dst, buf)` et de `recv_from(buf)`. Associé à `SlabPage` et `LocalSlabPool`, il évite toute allocation sur le tas en régime permanent, active automatiquement le traitement par lots `UDP_SEGMENT` sous Linux et fonctionne de manière transparente sous Windows et macOS.
- Découplage du plan de contrôle et du plan de données : `ControlBootstrap` et `ControlChannel` ne gèrent que l’établissement de la signalisation initiale et la distribution de messages sans couplage, et prennent en charge l’amorçage via SSH stdio, relais, transport personnalisé ou connexion directe.
- Perçage de trous symétrique et enfichable : `PunchStrategy<B, H>` unifie l’encapsulation de `initiate` côté actif et de `respond` côté passif ; les stratégies Cone, Sym (y compris la matrice de sockets EasyTier 84/25 et la diffusion de ports LCG sur un cycle complet) et d’ouverture TCP simultanée sont toutes intégrées à `mpath-punch` ; `DualStackProfile` fait concourir simultanément quatre canaux indépendants — IPv4 public, IPv6 public, IPv4 de réseau overlay/interne (Tailscale / LAN) et IPv6 de réseau overlay — ; la session est établie dès qu’un canal aboutit, tandis que les autres sont agrégés à chaud en ligne via `HioMpPathAdder` ; la découverte de la MTU de chemin distingue les familles IPv4 `1340->1472 B` et IPv6/overlay `1200->1452 B`, en associant la protection `dont_frag_ok`, le rétrécissement de la borne supérieure sans RTT grâce à `EMSGSIZE` et la détection des trous noirs sur flux mixtes, avec abaissement de palier et nouvelle exploration selon les besoins.
- Ordonnancement multichemin asynchrone non bloquant et contrôle de congestion par flux : chaque chemin bloquant est vidé de manière asynchrone par une tâche TX dédiée, ce qui élimine le blocage en tête de file causé par les chemins lents ; `StreamClass` attribue `Highspeed` aux flux à haut débit et à la demande (découplage du gradient de latence et des pertes aléatoires, déverrouillage adaptatif de la réexploration en cas de limitation trTCM), et `Smooth` aux flux de synchronisation en arrière-plan ; l’ordonnancement ECF/BLEST des RTT hétérogènes évite que la combinaison de chemins sur l’Internet public et de tunnels à faible latence ne déclenche un blocage dû au réordonnancement ; les sous-chemins TCP déclarant `RELIABLE_STREAM` ignorent la retransmission au niveau paquet et le second contrôle de congestion.

## Choix d’une solution de simulation réseau et cadre intégré

Le tableau ci-dessous compare les solutions courantes de simulation réseau en Rust :

| Solution                 | Mécanisme de fonctionnement                                                                              | Niveau applicable                                           | Adéquation avec `hio` et la machine à états de transport                                                                                                                                                        |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Horloge virtuelle déterministe et files composables                                                      | Pile de protocoles UDP / QUIC                               | Approche conceptuellement la plus proche, mais sans prise en charge native d’`AsyncLink<OwnedBuf>` ni de la matrice NAT multichemin                                                                             |
| `turmoil`                | Interception de `tokio::net` pour injecter latence et pertes de paquets                                  | Services distribués Tokio                                   | Lié à `tokio`, inadapté au modèle sans E/S et à `hio`                                                                                                                                                           |
| `madsim`                 | Remplacement de l’environnement d’exécution Tokio et interception de l’horloge et des sources aléatoires | Tests déterministes de clusters Tokio                       | Fortement lié à `tokio`, avec un couplage important à l’environnement d’exécution                                                                                                                               |
| `Linkem`                 | Interfaces réseau virtuelles Linux `netns` et `netem` du noyau                                           | Tests de charge en boîte noire de binaires réels sous Linux | Nécessite les privilèges root sous Linux et ne permet pas une reproduction locale à granularité milliseconde sous macOS                                                                                         |
| [mpath-sim](./mpath-sim) | Horloge déterministe à événements discrets, `LinkProfile` et NAT virtuel à 9 états                       | Noyau de protocole, machine de perçage et pilote `hio`      | Aucune dépendance d’exécution externe ; reproduction en moins de 10 s, à granularité milliseconde, des pertes sur réseau étendu, de la limitation de débit par seau à jetons des FAI et du perçage de trous NAT |

Le paquet de simulation définit `publish = false` dans `Cargo.toml`. Les problèmes sont d’abord reproduits et corrigés hors ligne dans [mpath-sim](./mpath-sim), puis validés par des essais réels sur plusieurs machines via l’Internet public.

## Inventaire des modules

L’espace de travail comprend 17 paquets fortement cohésifs, avec, sur l’ensemble des paquets, des contrôles statiques imposant zéro `Arc` / `Mutex` / variable atomique et un recours systématique à `ihash` :

### Interfaces de base et couche protocolaire

- [mpath-codec](./mpath-codec) : codec binaire définissant `Reader`, `Writer`, `Encode` et `Decode`.
- [mpath-link](./mpath-link) : modèle d’adresses de liaison et de bits de capacité sans couplage à l’environnement d’exécution, définissant l’interface asynchrone sans copie `AsyncLink<B: OwnedBuf>`.
- [mpath-ctl](./mpath-ctl) : abstraction découplée de l’établissement des connexions du plan de contrôle et des canaux de signalisation, définissant `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` et un `ControlMsg` partitionné par domaines.
- [mpath-doh](./mpath-doh) : résolveur DoH RFC 8484 multisource basé sur `hio`, avec liste blanche intégrée d’adresses IP d’amorçage en Chine et à l’étranger, requêtes de couverture concurrentes et filtrage de l’empoisonnement.
- [mpath-nat](./mpath-nat) : modèle `NatType` à 9 états, codec STUN RFC 5389, `NatClassifier` et codecs sans état pour NAT-PMP (RFC 6886) / PCP (RFC 6887).
- [mpath-pubip](./mpath-pubip) : détection des adresses IPv4 / IPv6 publiques double pile, extraction par catégories des adresses de réseaux overlay (Tailscale/WireGuard), BT IPv6 Mainline DHT (BEP 32 / BEP 42) avec amorçage à froid par miroirs universitaires, surveillance multiplateforme des événements de déconnexion et cache SPSC intercœurs.
- [mpath-obfs](./mpath-obfs) : prend en charge un en-tête d’obfuscation `ihash` ultrarapide (20 octets) et un AEAD matériel en une passe `AES-128/256-GCM` / `AEGIS-128L` (32 octets), avec démultiplexage de session en `O(1)` et fenêtre glissante anti-rejeu de `2048` bits.

### Contrôle de congestion, noyau, perçage de trous et couche d’exécution

- [mpath-cc](./mpath-cc) : moteur de contrôle de congestion à énumération statique multistratégie (`Congestion` encapsule l’état partagé `CoreState` et couvre les stratégies `Highspeed`, `Smooth`, `Balanced` et `Fixed`, ainsi que la commutation à chaud).
- [mpath-core](./mpath-core) : machine à états ARQ multichemin purement sans E/S, offrant des espaces de numérotation de paquets indépendants, le suivi des paquets en vol par anneau de longueur fixe `FlightRing`, la bitmap glissante `RecvBitmap`, un `SNACK` 64 bits interchemins, la réduction de fréquence `ACK_FREQUENCY`, le retrait par `SkipSeq`, le contournement `RELIABLE_STREAM`, le clonage micro-redondant des paquets de queue et le chemin de réception sans copie `on_datagram_bytes`.
- [mpath-punch](./mpath-punch) : coordination du perçage concurrent double pile et implémentation multistratégie, avec `DualStackProfile`, `PunchCoordinator` et les stratégies intégrées Cone UDP (`0x0200`), balayage prédictif pour NAT symétrique (`0x0300`) et ouverture TCP simultanée (`0x0400`).
- [mpath-hio](./mpath-hio) : environnement d’exécution asynchrone monocœur sans copie et supports de transport basés sur `hio`, fournissant `SlabPage`, `LocalSlabPool`, l’émission et la réception par lots, les déchargements `UDP_SEGMENT` / `ECN_ECT0`, la roue de temporisation à bitmap à 4 niveaux `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, l’ajout dynamique de chemins à chaud par `HioMpPathAdder`, la récupération des emplacements de chemins morts et `MpShardHandle`.
- [mpath-boot](./mpath-boot) : couche d’amorçage réutilisable pour le perçage de trous sur 4 canaux double pile, la course UDP, l’ouverture TCP simultanée, l’agrégation à chaud et l’itinérance, directement exploitable par des outils de niveau supérieur tels que `msync` et `bbb`.
- [mpath-ssh](./mpath-ssh) : canal asynchrone de plan de contrôle SSHv2 implémenté nativement sur `hio`, permettant de transporter `ControlMsg` via les flux standard sans lancer de processus `ssh` externe.

### Terminaux applicatifs, moteur de synchronisation et paquet de simulation

- [bbb-term](./bbb-term) : machine à états de terminal sans dépendance d’exécution (analyseur VT, calcul différentiel de la grille Screen, rendu incrémentiel ANSI et moteur d’écho local spéculatif).
- [bbb](./bbb) : terminal interactif multiplateforme multichemin pour réseaux dégradés et outil d’exécution de commandes sur une ligne, associant le perçage de tous les canaux par `mpath-boot`, l’écho prédictif de `bbb-term` et la reconnexion automatique transparente.
- [msync](./msync) : moteur de synchronisation incrémentielle multichemin haut débit, reposant sur le découpage FastCDC, la comparaison de condensés de plages, la transmission incrémentielle directe sans RTT, `Rc<[ChunkMeta]>` et un `ComputePool` SPSC par cœur, la transmission transparente `zstd` adaptative, l’amorçage du contrôle par SSH, un pool multiport fixe à randomisation par le système d’exploitation et une concurrence UDP/TCP découplée.
- [mpath-sim](./mpath-sim) : paquet de simulation réseau déterministe à événements discrets, de limitation de débit par seau à jetons des FAI, de relais multiplexé `RelayLink` avec `ChannelData`, de NAT virtuel à 9 états, d’injection de pannes de bout en bout et de tests de perçage de trous NAT (`publish = false`).
