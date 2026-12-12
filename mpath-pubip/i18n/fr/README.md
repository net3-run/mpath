# Adresses publiques à double pile et détection de la topologie réseau

`mpath-pubip` fournit une détection asynchrone des adresses publiques IPv4/IPv6 à double pile pour le NAT traversal multi-chemins, une classification du comportement STUN multi-sources, un démarrage à froid du DHT Mainline IPv6 de BitTorrent, ainsi qu'une écoute de reconnexion multiplateforme en cas de rupture de liaison.

Il sépare les adresses publiques des interfaces physiques, les adresses virtuelles du réseau de recouvrement et les adresses privées du réseau local : la découverte des adresses publiques fait l'objet d'un vote consensuel par quorum de fournisseurs issus de différents ASN, afin d'éviter la falsification par un nœud unique ; le réseau de recouvrement identifie automatiquement Tailscale / WireGuard / ZeroTier et exclut `docker`, `clash` ainsi que `198.18.0.0/15`.

## Utilisation et interfaces

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Démarrage du service d'arrière-plan d'écoute des adresses publiques et des changements réseau du système
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Attente du premier consensus de quorum obtenu grâce à la détection STUN à double pile et au DHT de BT
    let snap = svc.wait_ready(Duration::from_secs(3)).await?;
    println!(
      "v4={:?} ({:?}) v6={:?} ({:?})",
      snap.v4, snap.nat_v4, snap.v6, snap.nat_v6
    );
    clear_default();
    OK
  })
}
```

### `PubIpService`

Service de détection à double pile et de maintien d'activité s'exécutant dans la boucle d'événements `hio` :

- les détections IPv4 et IPv6 s'exécutent en parallèle et ne se bloquent pas mutuellement lorsqu'une pile est indisponible ;
- concurrence compensée basée sur l'EWMA RTT et un refroidissement exponentiel, avec vote par groupe de fournisseurs (`ConsensusTally`) ;
- intégration de `PlatformNetMonitor` (`AF_NETLINK` sous Linux, `PF_ROUTE` sous macOS et basculement vers un sondage multiplateforme) ; un rafraîchissement est déclenché, après un délai d'anti-rebond, en cas de modification d'une interface réseau ou d'une route.

### `DhtProber` et démarrage à froid par miroir

après avoir interrogé en priorité les enregistrements AAAA des nœuds racines BitTorrent via le DoH d'Alibaba, Tencent et autres fournisseurs [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh), des requêtes BEP 32 / BEP 42 contenant `"want": ["n4", "n6"]` sont envoyées. Si nécessaire, les fichiers `.torrent` officiels d'Ubuntu des miroirs TUNA de Tsinghua et de l'Université des sciences et technologies de Chine sont récupérés afin d'amorcer à froid le réseau DHT local à faible latence via le tracker IPv6 et les paquets `PORT` de BT.

### Lecture d'instantanés et réplication entre cœurs

`current` fournit une lecture locale au thread, sans allocation, du dernier instantané.

`replica_channel()` crée un canal SPSC ; `add_replica_tx(tx)` attache l'expéditeur au service et envoie immédiatement une copie de l'instantané courant. `spawn_replica_listener(rx)` lance un écouteur miroir sur un cœur worker, permettant de partager les points de terminaison publics sans recourir à des verrous d'exclusion mutuelle ni à des variables atomiques.

`trigger_refresh()` demande au service d'arrière-plan de lancer immédiatement une détection.

## Options de fonctionnalités

par défaut, les dépendances lourdes ne sont pas activées, ce qui permet à `bbb` et au noyau `msync` de conserver une empreinte sans TLS :

- `doh` : résolution DoH selon la RFC 8484, intégrant [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) ainsi que la pile TLS/requêtes de `hio` ;
- `dht` : encodage/décodage du DHT Mainline de BitTorrent, permettant une détection en ligne lorsqu'il est associé à `doh` ;
- `mirror` : démarrage à froid par miroir du DHT IPv6, impliquant `doh` et `dht` ;
- `netmon` : écoute native des événements réseau via `AF_NETLINK` sous Linux et `PF_ROUTE` sous macOS ; en l'absence d'activation, un sondage périodique est utilisé en secours ;
- `full` : activation de toutes les fonctionnalités ci-dessus.

La réflexion STUN, l'analyse des cartes réseau locales, le vote consensuel et les types de configuration sont toujours disponibles.
