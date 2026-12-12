# Detectie van dubbelstack openbare adressen en netwerktopologie

`mpath-pubip` biedt asynchrone detectie van dubbelstack openbare IPv4 / IPv6-adressen voor multipath NAT-traversal, classificatie van multi-source STUN-gedrag, cold start van BitTorrent IPv6 Mainline DHT en cross-platform monitoring van herverbinding na verbindingsverlies.

Het scheidt de openbare adressen van fysieke netwerkinterfaces, de virtuele adressen van overlay-netwerken en de privéadressen van lokale netwerken: de openbare adresdetectie wordt uitgevoerd door aanbieders met verschillende ASN's via meerderheidsconsensus-stemming, om vervalsing door een enkele node te voorkomen; overlay-netwerken worden automatisch geïdentificeerd als Tailscale / WireGuard / ZeroTier, en `docker`, `clash` en `198.18.0.0/15` worden uitgesloten.

## Gebruik en interfaces

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Start de achtergrondservice voor het monitoren van openbare adressen en systeemnetwerkveranderingen
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Wacht tot de eerste dubbelstack STUN- en BT DHT-detectie een meerderheidsconsensus bereikt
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

Dubbelstackdetectie- en keep-alive-service die draait in de `hio`-eventloop:

- IPv4 en IPv6 worden onafhankelijk parallel gedetecteerd; als één stack niet beschikbaar is, blokkeert dit de andere niet;
- Een hedging-racer gebaseerd op EWMA RTT en exponentiële cooldown, die per aanbieder-groep stemt (`ConsensusTally`);
- Integreert `PlatformNetMonitor` (Linux `AF_NETLINK`, macOS `PF_ROUTE` en cross-platform polling als fallback), die na een verandering in netwerkinterface of routing een refresh triggert na een debounce-venster.

### `DhtProber` en cold start van mirrors

Via [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) worden eerst de AAAA-records van BitTorrent-rootnodes opgevraagd via DoH van Alibaba, Tencent, enz., en worden BEP 32 / BEP 42-verzoeken met `"want": ["n4", "n6"]` verzonden. Indien nodig worden de officiële Ubuntu `.torrent`-bestanden van de Tsinghua TUNA- en USTC-mirrors opgehaald om via IPv6 Trackers en BT `PORT`-berichten een lokale DHT-netwerk met lage latentie te cold starten.

### Snapshot-lezen en cross-core replicatie

`current` biedt thread-lokale, zero-allocation toegang tot de meest recente snapshot.

`replica_channel()` creëert een SPSC-kanaal; `add_replica_tx(tx)` koppelt de zender aan de service en pusht onmiddellijk een kopie van de huidige snapshot. `spawn_replica_listener(rx)` start een mirror-monitor op een worker-core, waardoor openbare eindpunten gedeeld kunnen worden zonder mutexen of atomische variabelen.

`trigger_refresh()` verzoekt de achtergrond om onmiddellijk een detectie uit te voeren.

## Feature-schakelaars

Zware afhankelijkheden zijn standaard niet ingeschakeld, waardoor `bbb` en de kern `msync` een TLS-vrije omvang behouden:

- `doh`: RFC 8484 DoH-resolutie, introduceert [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) en de TLS/verzoekstack van `hio`;
- `dht`: BitTorrent Mainline DHT-encodering/decodering, kan in combinatie met `doh` online detectie uitvoeren;
- `mirror`: Cold start van IPv6 DHT-mirrors, impliceert `doh` en `dht`;
- `netmon`: Native netwerkevent-monitoring via Linux `AF_NETLINK` / macOS `PF_ROUTE`, valt terug op polling als niet ingeschakeld;
- `full`: Alle bovengenoemde features.

STUN-reflexie, scan van lokale netwerkkaarten, consensusstemming en configuratietypes zijn altijd beschikbaar.
