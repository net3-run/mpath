# Couche d’adaptation au transport multichemin basée sur hio

`mpath-hio` raccorde la session sans E/S de [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) à l’environnement d’exécution [hio](https://atomgit.com/net3/hio).

Une tâche de réacteur détient l’état de la session, plusieurs tâches d’émission et de réception pilotent les liens sous-jacents, et les appelants situés sur d’autres threads communiquent avec le réacteur au moyen de descripteurs de fragments bornés. Ce crate se limite à l’adaptation : pool de pages zéro copie, supports UDP/TCP, multiplexage de ports partagés et hôte de hole punching ; il ne réimplémente ni l’environnement d’exécution ni l’ordonnancement de hio.

## Comparaison des performances

${ ./bench/overview.md }

## Utilisation et interfaces

```rust
//! Illustre l’établissement d’une session UDP multichemin à deux liens sur l’environnement d’exécution hio, ainsi que la transmission d’un flux.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Le serveur lie deux liens UDP sur le port 0 et n’occupe réellement les ports qu’après accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Le client lie deux liens à la même adresse et établit deux chemins symétriques avec l’adresse réelle du serveur
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Ouvre un flux ordonné haut débit, puis ferme immédiatement le sens d’écriture avec FIN après l’envoi
    let stream = client
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;
    client
      .handle()
      .send(stream, Bytes::from_static(b"hello mpath-hio"), true)
      .await?;

    let chunk = server
      .handle()
      .recv()
      .await
      .ok_or_else(|| io::Error::other("no chunk"))?;
    println!("{} octets reçus", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Le code complet est disponible dans [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` et `LocalSlabPool`

`SlabPage` est une page réutilisable issue d’une arena locale au thread, avec `SLAB_CAP` fixé à 2 KiB. Elle implémente `mpath_link::OwnedBuf` et utilise un curseur d’en-tête pour suivre l’espace réservé :

- `clear` / `copy_from` / `try_copy_from` : réécrivent le contenu en réutilisant le même bloc de mémoire.
- `reserve_head` / `advance` / `unadvance` : ajoutent ou retirent des en-têtes en place sur le lien, sans déplacer la charge utile.
- `prepare_for_rx` / `prepare_len` : ajustent la longueur et la zone accessible en écriture avant la réception.

`LocalSlabPool::new(prealloc)` préalloue l’arena, `take` récupère la page par défaut, `take_for(cap)` récupère la plus petite page pouvant contenir `cap`, `SlabPage` est immédiatement restitué au pool lors de son `Drop`, `trim_idle_rss` rend les pages physiques au système en période d’inactivité.

### Supports UDP et TCP

`HioUdpLink` encapsule un socket UDP optimisé et implémente `AsyncLink<SlabPage>` :

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li` : socket unique ou pool de ports séquentiels.
- `bind_reuse_port` : permet à des workers multicœurs de partager le même port, le noyau se chargeant de la répartition par flux.
- La construction détecte GSO et `UDP_GRO` sous Linux ; `with_mtu` remplace la MTU de chemin annoncée.
- `set_ttl` définit le TTL IPv4 ou le nombre de sauts IPv6, tandis que `set_ecn` active ou désactive le marquage ECN sortant.

`TcpLink` fournit un flux fiable à encadrement `[u16_be longueur | charge utile]`, déclare `LinkCaps::RELIABLE_STREAM` et gère l'envoi et la réception par encadrement grâce à un en-tête réservé de 2 octets et un tampon adaptatif `BytesMut` sans copie (fournit également `recv_frame_bytes_mut` pour extraire directement une trame `BytesMut` contrôlable). `connect` établit le lien, `connect_reuse` et `sim_open_reuse` prennent en charge l'ouverture simultanée TCP, `TcpListener::bind` et `accept` acceptent les connexions. `TcpError` et `TcpResult` centralisent les erreurs.

### `HioMpConn` et `HioMpListener`

`HioMpConn` est le descripteur de connexion d’une session unique ; le réacteur sous-jacent continue de fonctionner jusqu’à la fermeture :

- `connect(link_li, peer_addr_li, cfg)` : connexion du client, les chemins étant établis par paires `(link, peer_addr)`.
- `listen(link_li, cfg)` : le serveur établit une session sur des liens déjà liés.
- `from_punched(role, path_li, cfg)` : utilise directement les `PunchedPath` obtenus par hole punching, en conservant une correspondance biunivoque entre les extrémités locales et distantes.
- `handle()` : obtient un `&MpShardHandle` destiné aux workers répartis sur plusieurs cœurs.
- `local_addr_li()` : adresses de liaison des liens sous-jacents.
- `path_adder()` / `add_punched_path` / `add_punched_path_li` : ajoutent à chaud des chemins à une session en cours d’exécution.
- `path_delivered_li()` / `path_rx_byte_li()` : cumuls, par chemin, des octets acquittés / reçus (RX).
- `telemetry()` : descripteur non propriétaire permettant de lire la télémétrie.
- `into_handle()` : consomme le descripteur et en extrait le `MpShardHandle` afin de le déplacer entre threads.

`HioMpListener::plan(addr, port_cnt, cfg)` se contente d’enregistrer un plan de liaison ; lors d’`accept`, il lie les ports dans l’environnement d’exécution hio et renvoie un `HioMpConn<HioUdpLink>` côté serveur ; `plan_addr_li` permet de réutiliser des adresses spécifiées.

### Descripteur de session partagé `MpSessionHandle`

`HioMpConn` et `MuxSessionHandle` réutilisent tous deux `MpSessionHandle` par l’intermédiaire de `Deref` ; les méthodes relatives aux flux, aux datagrammes, à la négociation initiale et aux statistiques ne sont implémentées qu’une seule fois :

- `open_stream` / `send` / `recv` : flux fiables.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram` : datagrammes non fiables.
- `close` : fermeture en douceur.
- `wait_established` / `is_established` : attendent ou vérifient l’achèvement de la négociation initiale.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into` : statistiques et instantanés des chemins.
- `handle()` : obtient un `MpShardHandle`.

### `MpShardHandle`

Descripteur borné entre les coroutines multicœurs et le réacteur, prenant en charge `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, l’émission et la réception de datagrammes ainsi que `close`. Il évite de faire sortir l’état de session `Rc<RefCell<_>>` du thread du réacteur.

### `HioMpMux` et `MuxSessionHandle`

`HioMpMux` multiplexe un port UDP partagé et un port d’écoute TCP en fonction d’ID de session obfusqués :

- `new(udp_li, tcp_listener_li)` : démarre un multiplexeur monothread.
- `register(key, cfg)` : enregistre une session avec une `ObfsKey` et renvoie un `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link` : rattachent des supports d’itinérance ou de repli à une session existante.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li` : requêtes du plan de gestion.
- `send_punch` : envoie des paquets de sonde de hole punching obfusqués depuis le socket UDP partagé.
- `dial_mux_tcp` : se connecte au port d’écoute TCP partagé du pair et effectue l’authentification.

`MuxSessionHandle` est le descripteur d’une session unique enregistrée dans `HioMpMux` :

- `session_id()` : identifiant de la session enregistrée.
- `path_cnt()` : nombre actuel de chemins enregistrés auprès du multiplexeur.
- Les autres méthodes relatives aux flux, aux datagrammes, à la négociation initiale et aux statistiques réutilisent `MpSessionHandle` par l’intermédiaire de `Deref`.

`mux_driver_cfg`, `mux_runtime_builder` et `tcp_rx_cap` fournissent la configuration recommandée pour le serveur.

### Hôte de hole punching

`HioPunchHost` implémente le `PunchHost` de [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) et fournit la liaison UDP, des pools de ports, l’ouverture simultanée TCP, la temporisation et une horloge, ce qui permet aux stratégies de hole punching de s’exécuter directement sur de vrais sockets.

`ObfsPunchHost::new(key, dir_client)` ajoute par-dessus une couche [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs), permettant à toutes les stratégies de hole punching de fonctionner de manière transparente sur des liens obfusqués ; `new_aead256` utilise des clés AES-256-GCM directionnelles.

### Crates associés

- [hio](https://atomgit.com/net3/hio) : environnement d’exécution asynchrone sous-jacent fondé sur les complétions, et sockets.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) : machine à états du protocole multichemin.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) : abstraction de lien et trait de tampon.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) : obfuscation et encapsulation AEAD.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) : stratégies et coordination du hole punching.

## Détails de l’évaluation des performances

${ ./bench/detail.md }
