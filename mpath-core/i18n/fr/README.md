# Protocole de transmission fiable multi-chemins

`MpSession` est une machine à états de transmission fiable multi-chemins, sans I/O : l'appelant y soumet les datagrammes reçus et un `Instant`, et en extrait les datagrammes à envoyer. La poignée de main, les espaces de numéros de paquets indépendants par chemin, la retransmission sélective entre chemins, l'orchestration des flux et le contrôle de congestion sont gérés au sein de la machine à états.

Au sein d'une même session, le canal d'envoi `Control` / `Highspeed` / `Smooth` peut être sélectionné par flux ; chaque chemin maintient deux canaux de contrôle de congestion, l'un haute vitesse et l'autre lisse. Les chemins peuvent être ajoutés, retirés, repris sur place et réassociés, afin de prendre en charge le multi-cartes réseau, le roaming et le basculement de secours.

Le noyau ne dépend d'aucun runtime asynchrone. Le format filaire réutilise [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), les algorithmes de congestion réutilisent [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), et les pilotes asynchrones sont disponibles dans [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) et [hio](https://atomgit.com/net3/hio).

## Performances

${ ./bench/overview.md }

## Utilisation et interface

```rust
//! ! Démonstration de l'établissement de deux pairs `MpSession` sans runtime sur une file en boucle mémoire, avec échange de données.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Extraire les datagrammes à envoyer du tour courant et les transmettre un par un au pair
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

  // Le serveur prédéfinit son port local, le client ajoute activement le chemin du serveur
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Aller-retour de poignée de main jusqu'à ce que les deux parties passent en `Active`
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Ouvrir un flux ordonné haute vitesse, y écrire puis le terminer
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Piloter le réassemblage côté pair et extraire le bloc complet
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

`new(role, cfg, local_port_li, now)` crée une session ; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` interrogent l'état de la connexion.

L'entrée des données est `on_datagram(path_id, &[u8], now)` et `on_datagram_bytes(path_id, Bytes, now)` en zéro copie ; la valeur renvoyée est le nombre d'octets consommés. La sortie des données est `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, ou `poll_transmit_into` avec `TxSink` pour écrire sur place dans le pool de tampons de l'appelant. `next_timer(now)` renvoie l'instant du prochain pilotage requis.

Interface de flux : `open_stream(class, ordered)` crée un flux, `queue_send` / `queue_send_or_return` y écrit, `finish_stream` termine l'envoi, `poll_chunk` extrait un `Chunk { stream, data, fin }`, et `set_stream_class` permet de commuter le canal en place sur un flux actif.

Les datagrammes non fiables au niveau session sont gérés par `max_datagram_payload`, `queue_datagram` et `poll_datagram`.

### Gestion des chemins

`add_path` / `add_path_with_caps` / `add_path_with_meta` ajoutent un chemin et renvoient son numéro. `add_path_with_meta` sélectionne le MTU initial et le plafond de sonde selon la famille d'adresses : IPv4 démarre à 1340 octets, plafond 1472 ; IPv6 démarre à 1200 octets, plafond 1452 ; l'indice de trame géante peut atteindre 8972. En présence de `MAY_FRAGMENT`, la sonde ascendante est ignorée ; si la fragmentation n'est pas prise en charge, `on_path_emsgsize` rétrécit le plafond en zéro RTT, puis explore vers le haut par paliers avec pas d'arrêt anticipé. Si les petits paquets transitent normalement mais que les gros sont perdus de manière consécutive, un trou noir est détecté : le MTU redescend à 1200, puis la resonde se fait avec une reculation de 3, 8, 15 et 30 secondes.

- `add_path_at` reprend sur place un slot retiré avec un nouveau lien, en conservant l'état des numéros de paquets de la ligne.
- `retire_path` / `retire_stale_path` retire un chemin donné ou un chemin sans réponse depuis longtemps ; `free_path_slot_cnt` interroge le nombre de slots récupérables.
- `rebind_path` réassocie le pair après un changement d'adresse ; `find_rebind_path` recherche les chemins réassociables.
- `on_path_lost` marque le chemin comme perdu ; `drain_path` le ferme après avoir drainé les paquets en transit.
- `register_peer_addr` / `is_known_peer` entretiennent les adresses de pair acceptables ; `observed_addr` / `announce_observed_addr` traitent l'adresse NAT observée.

### Flux, congestion et datagrammes

`StreamClass` distingue `Control` (signalisation et annuaire), `Highspeed` (lots en premier plan) et `Smooth` (arrière-plan et faible latence) ; l'ordre de planification est `Control > Highspeed > Smooth`, `Smooth` bénéficiant d'un plancher anti-étoilage. `set_congestion_mode(mode, now)` commute le mode `mpath-cc` sur l'ensemble des chemins non fiables.

`PathState` prend les valeurs `Probe`, `Active`, `Standby`, `Draining`, `Closed` ; `is_live` détermine si le chemin peut encore porter du trafic. `CloseReason` distingue fermeture normale, expiration du délai, occupé, erreur de protocole, refus, incompatibilité de version et incohérence de session.

### Supervision

`stats()` renvoie `SessionStats`, comprenant l'état, le numéro de session, le nombre de chemins, le nombre de chemins actifs, la fenêtre et les octets en transit, le débit de livraison et le débit de pacing, le `srtt` minimal, le délai d'attente maximal, le taux de perte maximal, le nombre de paquets retransmis, le tampon de réception et la file d'envoi.

`path_stat_into(&mut Vec<PathStat>)` remplit un instantané par chemin ; les champs comprennent `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` fournissent des requêtes unitaires.

### Format filaire et FEC

Le module `wire` exporte l'en-tête de 11 octets, les frames composables, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` et `PacketKind`, permettant de construire ou d'inspecter des paquets en dehors d'une session.

Le module `fec` exporte `FecEncoder`, `FecDecoder` et `FecParityFrame`, offrant un codage correcteur d'erreurs avant (FEC) en dehors de la session ; `fec_group_len` et `fec_parity_cnt` de `MpConfig` contrôlent les ratios par défaut au sein de la session.

### Configuration

| Champ                              | Valeur par défaut | Signification                                       |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472       | MTU initial et plafond                              |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB    | Fenêtre de session                                  |
| `path_max`                         | 32                | Nombre maximal de chemins                           |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16         | ACC différé et à fréquence réduite                  |
| `keepalive` / `idle_timeout`       | 15 s / 60 s       | Maintien de connexion et délai d'inactivité         |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0             | Taille du groupe FEC et nombre de paquets de parité |
| `cc`                               | Par défaut        | Configuration du contrôle de congestion par chemin  |

## Détails des benchmarks de performance

${ ./bench/detail.md }
