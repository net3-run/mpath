# Rekurssive DoH-Auflösung über mehrere Quellen

`mpath-doh` implementiert auf Basis der single-core completion-basierten asynchronen Runtime von [hio](https://atomgit.com/net3/hio) einen RFC-8484-DoH-Resolver. Bei der Initialisierung sind Bootstrap-IPs für inländische (Alibaba, Tencent, 360) und internationale (Cloudflare, Google, Quad9) verschlüsselte Nodes bereits eingebettet, sodass eine parallel wettlaufende Auflösung ohne Klartext-DNS möglich ist.

Intern sichert adaptives Hedging, TTL-begrenzte Caches und Poisoning-Filterung die Verfügbarkeit und Latenz; die gesamte Kette verwendet weder `Arc`, Sperren noch atomare Operationen.

## Verwendung und Schnittstelle

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Konstruktion eines mehrquellenbasierten Parallelwettlauf-Resolvers mit statischen IPs für inländische und internationale DoH-Nodes
    let resolver = DohResolver::new(DohCfg::default());
    // Parallele Auflösung von AAAA- und A-Recorden mit automatischer Filterung von Poisoning oder nicht-öffentlichen Adressen
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Resolver-Konstruktion

`DohResolver::new` erstellt auf Basis von `DohCfg` einen threadlokalen Resolver. Jeder Upstream ist mit einer eigenständigen Bootstrap-IP-Whitelist verbunden; standardmäßig haben inländische Nodes Vorrang, und die Verteilung erfolgt gruppenweise über mehrere Betreiber.

### Auflösungsverfahren

`resolve_a`, `resolve_aaaa`, `resolve_txt` und `resolve_dual` führen alle parallel über adaptives Hedging den Wettlauf durch. Bei einem `NxDomain`-Treffer wird die Semantik der autoritativen Negativantwort beibehalten; `resolve_dual` sendet AAAA- und A-Abfragen gleichzeitig und reduziert so die Latenz der ersten Paketverbindung im Dual-Stack.

### Antwortfilterung

`is_sane_dns_ip` prüft, ob die Antwortadresse einem global routbaren öffentlichen Adressbereich zugeordnet ist, und blockiert private Netzsegmente, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo sowie gängige DNS-Poisoning-Schwarze-Loch-IPs.
