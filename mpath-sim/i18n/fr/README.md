# Réseau déterministe et simulateur NAT

`mpath-sim` permet d'exécuter des protocoles multipath entièrement en mémoire : une horloge virtuelle fait avancer des événements discrets, une passerelle NAT à 9 états détermine les mappages et les filtrages, et les liaisons appliquent selon leur configuration des retards, des pertes de paquets et des limitations de débit. Le même code peut simuler en quelques millisecondes des scénarios WAN de plusieurs minutes, avec des résultats reproductibles.

Il ne se lie à aucune carte réseau réelle et ne dépend pas d'un environnement d'exécution asynchrone. Via `SimWorld`, il expose les nœuds, les sockets, les liaisons et l'hôte de percée, afin que les tests unitaires et les cas de régression puissent les piloter directement.

## Utilisation et interfaces

```rust
//! Démonstration de l'achèvement d'un handshake et de la transmission d'un flux dans un réseau virtuel déterministe.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Une graine fixe rend les pertes de paquets, le gigue et la synchronisation entièrement reproductibles.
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

  // Lie un socket virtuel et obtient l'adresse publique du serveur.
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Avance le temps virtuel de 2 ms à chaque itération, jusqu'à ce que le handshake soit terminé des deux côtés.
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

  // Envoie un flux, le lit à l'extrémité correspondante, puis termine avec un FIN.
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
  println!("À {:?} de temps virtuel, {} octets reçus", world.elapsed(), got.len());
  Ok(())
}
```

Le code complet est disponible dans [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` crée un handle de monde clonable ; la même graine et la même séquence d'opérations produisent toujours les mêmes résultats.

- `add_node` / `add_node_with_nat` : ajoute un nœud et son comportement NAT, et renvoie l'ID du nœud.
- `bind_socket` / `bind_socket_with_mtu` : lie un socket UDP ou TCP virtuel sur un nœud.
- `node_pub_addr` : récupère l'adresse publique d'un nœud après mappage NAT.
- `set_node_profile` / `set_socket_profile` : remplace les paramètres de liaison.
- `set_blackout` / `set_socket_blackout` : simule une interruption de liaison.
- `rebind_nat` : permet au nœud de changer d'IP publique, couvrant les scénarios de roaming.
- `node_stat` : lit les compteurs cumulés d'envoi/réception, de paquets perdus et de marquages ECN.
- `now` / `elapsed` / `advance_by` / `step` : avancent le temps virtuel.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace` : capture de paquets et trace des en-têtes paquet par paquet.

### `LinkProfile`

Décrit les caractéristiques physiques et opérateur d'un lien unidirectionnel ; les valeurs par défaut correspondent à un lien propre de 20 ms :

- `prop_delay`, `jitter` : délai de propagation et gigue uniforme.
- `bw_bps`, `queue_byte_cap` : bande passante de goul d'étranglement et limite de file DropTail.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn` : bac à jetons monodébit ou binaire, avec perte de paquets ou marquage ECN possible.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm` : pertes indépendantes et pertes en rafale de Gilbert-Elliott.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay` : réordonnancement et pics de latence à queue lourde.
- `ack_compress_span` : fusionne les petits ACK.
- `blackout`, `block_udp`, `mtu` : rupture de lien, blocage UDP uniquement, trou noir de MTU de chemin.
- `codel_target`, `codel_interval`, `codel_ecn` : gestion active de file d'attente CoDel.
- `tcp_rto` : délai d'attente de retransmission après perte de segment sur un support TCP fiable.

`SimLinkStat` agrège les octets/paquets émis/reçus par direction, ainsi que les causes de perte (aléatoire, file, bac à jetons, NAT, MTU, CoDel, trou noir), les marquages ECN et le compteur de retransmissions TCP.

### `SimNat`

`SimNat` est une passerelle réelle à état, routée par `NatType` : elle maintient des mappings indépendant de l'endpoint pour le NAT conique, alloue des ports par tuple de destination pour le NAT symétrique, et implémente respectivement le filtrage entrant indépendant de l'endpoint, lié à l'adresse et lié au port. `with_port_range` permet de restreindre ou d'élargir l'espace de ports de mapping, afin de créer des scénarios de symétrie stricte.

### Pilotage des sessions

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)` : avance l'envoi/réception et les minuteries d'une paire de sessions.
- `drive_flow_li(world, flow_li, step)` : avance simultanément plusieurs groupes de `SimFlow` partageant le même nœud de goul d'étranglement.
- `run_pair(world, future_a, future_b, max_sim_dur)` : interroge en parallèle deux futures dans le temps virtuel, adapté aux flux asynchrones tels que le punching.

### Punching et relais

`world.host(node_id)` retourne un `SimPunchHost` implémentant `mpath_punch::PunchHost`, permettant d'exécuter de véritables stratégies de punching sur des nœuds simulés. `SimControlPair::new(world, ep_a, ep_b, one_way)` crée une paire de canaux de contrôle avec délai de propagation, implémentant à la fois `ControlChannel` et `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` ajoute un en-tête `ChannelData` de 4 octets sur n'importe quel lien, permettant de réutiliser le trafic de relais par canal ; `RelayQueue::push_drop_oldest` et `PushOutcome` fournissent une file bornée et une politique d'éviction, tandis que `ChannelDataHdr` gère l'encodage/décodage de l'en-tête.

### Capture et traçage

`PcapWriter` écrit au format libpcap, facilitant l'inspection avec Wireshark ; `SimPacketTrace` enregistre pour chaque paquet émis le nœud, le type de paquet, le numéro de séquence et la longueur, servant à vérifier les ratios d'overhead et de FEC.

### Crates associés

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) : La session sans-I/O testée.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) : Abstraction des liens et des tampons.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat) : Définition des types NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) : Exécution des stratégies de perçage NAT sur un hôte simulé.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) : Implémentation de la même session sur un environnement d'exécution réel.
