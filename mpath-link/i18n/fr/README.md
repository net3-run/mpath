# Liaison de datagrammes sans données d'exécution

Définit pour la couche transport un modèle de liaison découplé de l'implémentation des sockets : `LinkAddr` / `LinkMeta` décrivent l'adresse, le MTU et les capacités, tandis qu'`AsyncLink` / `OwnedBuf` décrivent l'envoi et la réception asynchrones avec restitution de la propriété.

L' moteur multipath sélectionne la liaison selon `LinkAddr` et décide du traitement par lots, du GSO, de l'ECN et de la détection du MTU selon `LinkCaps`, sans avoir besoin de savoir si le support sous-jacent est UDP, TCP, un relais ou une boucle mémoire.

Le format de ligne est implémenté par [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ; le pilote asynchrone peut être raccordé à [hio](https://atomgit.com/net3/hio).

## Utilisation et interfaces

```rust
//! Démonstration de la construction et du codage/décodage aller-retour de `LinkAddr` et `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Après codage, le décodage depuis le même tampon doit restituer intégralement l'adresse.
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Lors de la liaison, les métadonnées statiques sont renseignées en une seule fois.
  let meta = LinkMeta {
    id: LinkId(1),
    kind: LinkKind::UdpV4,
    caps: LinkCaps::BATCH_SEND | LinkCaps::BATCH_RECV,
    mtu: 1472,
    gso_max_seg: 1,
    local: addr,
  };
  assert!(meta.kind.is_udp());
  Ok(())
}
```

### `LinkAddr` et `LinkMeta`

`LinkAddr` utilise une disposition unifiée pour représenter divers types d'adresses de liaison : `kind`, `port_hint`, 16 octets pour `ip` (IPv4 stocké sous la forme `::ffff:a.b.c.d`) et `scope_id` ; le codage à longueur fixe occupe `ADDR_WIRE_LEN` octets.

`unspec(kind)` génère une adresse de substitution ; `loopback_v4(port)` construit une adresse de bouclage IPv4 `127.0.0.1`, destinée aux tests et aux références de bouclage ; `from_socket_addr` / `from_tcp_addr` construisent l'adresse à partir d'un `SocketAddr` ; `to_socket_addr` ne renvoie un résultat que pour les adresses UDP/TCP ; `is_v4_mapped` indique si le préfixe d'IPv4 est mappé.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` déterminent si l'adresse est routable globalement, en excluant les plages privées, le CGNAT, les Fake-IP, les adresses de bouclage, les adresses liées à la liaison et les adresses documentaires ; `mpath-pubip` et `mpath-doh` réutilisent ce jeu de vérifications.

`LinkMeta` est une description qui ne change plus après la liaison : identifiant de la liaison `id`, type `kind`, capacités `caps`, limite maximale par paquet `mtu`, nombre maximal de segments GSO `gso_max_seg` et adresse locale `local`.

### Codage/décodage IP optionnel

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` utilisent un marqueur de famille d'un octet (`0` / `4` / `6`) suivi de 4/16 octets pour coder optionnellement un point final IPv4/IPv6, afin d'être réutilisés dans les messages de plan de contrôle de `bbb` et `msync`.

### `LinkKind` et `LinkCaps`

`LinkKind` couvre `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` et `Custom` ; `is_udp` / `is_tcp` / `is_socket` servent aux branchements conditionnels.

`LinkCaps` est un champ de capacités de type `u16` :

- `BATCH_SEND` / `BATCH_RECV` : envoi et réception par lots.
- `GSO` / `GRO` : déchargement de la segmentation à l'envoi et agrégation à la réception.
- `ECN` : lecture et écriture des marqueurs ECN.
- `IPV6` : liaison IPv6.
- `LOCAL_ONLY` : disponible uniquement localement.
- `RELIABLE_STREAM` : support de flux fiable et ordonné, sautant la retransmission au niveau paquet et le contrôle de congestion.
- `MULTIPLEX_RELAY` : format de trame multiplexée pour relais.
- `MAY_FRAGMENT` : fragmentation non garantie ; saute la détection ascendante du MTU.

### `RxMeta`

Métadonnées de réception terminée : `len` pour le nombre d'octets valides, `src` pour l'adresse distante, `gso_seg` pour le nombre de segments agrégés, `ecn` pour les bits ECN, `head` pour le décalage de début du texte clair et `buf_idx` pour l'index du slot. `plain` construit la valeur par défaut sans informations de déchargement.

### `AsyncLink` et `OwnedBuf`

`OwnedBuf` est une abstraction de propriété pour des tampons mutualisés : `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (renvoie `false` si la capacité est insuffisante), `truncate`, `capacity`, ainsi que les fonctions optionnelles `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` implémente déjà cette trait.

`AsyncLink<B: OwnedBuf>` ne lie pas l'exécution et les futures renvoyés n'imposent aucune contrainte `Send` :

- `meta` : renvoie `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)` : restitue le tampon après envoi ou réception, et renvoie `(résultat, buf)`.
- `recv_meta_from(buf)` : reçoit avec les métadonnées `RxMeta` ; `recv_meta_bytes` reçoit directement dans un `BytesMut` ; les backends non compatibles renvoient `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg` : chemins rapides non bloquants ; `None` indique `WouldBlock` ou une incompatibilité.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to` : réserve de l'espace en tête, encapsulation sur place et envoi de tampons déjà préparés.
