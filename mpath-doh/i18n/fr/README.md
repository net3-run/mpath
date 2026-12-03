# Résolution récursive DoH multi-source

`mpath-doh` implémente un résolveur DoH RFC 8484 sur le runtime asynchrone à cœur unique et par complétion [hio](https://atomgit.com/net3/hio). Au démarrage, les IP de bootstrap des nœuds chiffrés nationaux (Alibaba, Tencent, 360) et internationaux (Cloudflare, Google, Quad9) sont intégrées, permettant une résolution en course concurrente sans recourir au DNS en clair.

Un ordonnancement adaptatif par hedge, un cache borné par TTL et un filtrage anti-empoisonnement garantissent la disponibilité et la latence ; l'ensemble de la chaîne n'utilise ni `Arc`, ni verrous, ni opérations atomiques.

## Utilisation et interface

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Construit un résolveur multi-source en course concurrente, avec les IP statiques des nœuds DoH nationaux et internationaux intégrées
    let resolver = DohResolver::new(DohCfg::default());
    // Résout les enregistrements AAAA et A en parallèle et filtre automatiquement les adresses empoisonnées ou non publiques
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Construction du résolveur

`DohResolver::new` crée un résolveur local par thread à partir de `DohCfg`. Chaque amont est associé à une liste blanche d'IP de bootstrap indépendante ; par défaut, les nœuds nationaux ont la priorité, et la répartition est étalée par groupes d'opérateurs.

### Méthodes de résolution

`resolve_a`, `resolve_aaaa`, `resolve_txt` et `resolve_dual` procèdent tous par course concurrente avec hedge. En cas de `NxDomain`, la sémantique de la réponse négative autoritative est préservée ; `resolve_dual` émet simultanément les requêtes AAAA et A afin de réduire la latence de la première connexion en double pile.

### Filtrage des réponses

`is_sane_dns_ip` vérifie que l'adresse de réponse appartient à un intervalle public routable au niveau mondial, et intercepte les plages privées, le CGNAT (`100.64.0.0/10`), le Fake-IP, Teredo ainsi que les IP puits d'empoisonnement DNS courantes.
