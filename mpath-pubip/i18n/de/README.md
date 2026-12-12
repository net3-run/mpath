# Erkennung öffentlicher Dual-Stack-Adressen und Netzwerktopologie

`mpath-pubip` bietet für die Multi-Path-NAT-Durchdringung asynchrone Dual-Stack-Erkennung öffentlicher IPv4- und IPv6-Adressen, Verhaltensklassifizierung des Multi-Source-STUN, Coldstart für BitTorrent IPv6 Mainline DHT sowie plattformübergreifende Überwachung von Verbindungsabbrüchen und Wiederherstellungen.

Es trennt die öffentlichen Adressen physischer Netzwerkschnittstellen von den virtuellen Adressen des Overlay-Netzwerks und den privaten Adressen des lokalen Netzwerks: Die Entdeckung öffentlicher Adressen erfolgt durch Anbieter mit unterschiedlichen ASNs, die per Quorum-Konsens abstimmen, sodass einzelne Knoten keine gefälschten Daten einbringen können; das Overlay-Netzwerk erkennt automatisch Tailscale / WireGuard / ZeroTier und schließt `docker`, `clash` sowie `198.18.0.0/15` aus.

## Verwendung und Schnittstellen

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Hintergrunddienst zur Überwachung öffentlicher Adressen und Systemnetzwerkänderungen starten
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Warten, bis die erste Dual-Stack-STUN- und BT-DHT-Erkennung einen Quorum-Konsens erreicht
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

Dual-Stack-Erkennungs- und Keep-Alive-Dienst, der im `hio`-Event-Loop läuft:

- IPv4 und IPv6 werden jeweils parallel erkannt; bei Ausfall eines Stacks blockiert der andere nicht;
- Ein auf EWMA-RTT und exponentiellem Backoff basierender Hedging-Racer, der nach Anbietern gruppiert abstimmt (`ConsensusTally`);
- Integration von `PlatformNetMonitor` (Linux `AF_NETLINK`, macOS `PF_ROUTE` sowie plattformübergreifender Polling-Fallback), der nach Änderungen an Netzwerkschnittstellen oder Routen über eine Debounce-Zeitspanne eine Aktualisierung auslöst.

### `DhtProber` und Coldstart über Spiegelserver

Über [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) werden zunächst die AAAA-Einträge der BitTorrent-Root-Knoten von DoH-Anbietern wie Alibaba und Tencent abgefragt, woraufhin BEP-32-/BEP-42-Anfragen mit `"want": ["n4", "n6"]` gesendet werden. Bei Bedarf werden die offiziellen Ubuntu-`.torrent`-Dateien von den Spiegelservern TUNA der Tsinghua-Universität und der Chinesischen Universität für Wissenschaft und Technik heruntergeladen, um über IPv6-Tracker und BT-`PORT`-Nachrichten ein lokales DHT-Netzwerk mit niedriger Latenz per Coldstart zu starten.

### Lesen von Snapshots und kernübergreifende Replikation

`current` bietet threadlokalen Zugriff auf den neuesten Snapshot ohne Speicherzuweisung.

`replica_channel()` erstellt einen SPSC-Kanal; `add_replica_tx(tx)` bindet den Sender an den Dienst und schiebt sofort eine Kopie des aktuellen Snapshots. `spawn_replica_listener(rx)` startet auf einem Worker-Kern einen Spiegel-Listener, der öffentliche Endpunkte ohne Mutexe oder atomare Variablen teilen kann.

`trigger_refresh()` fordert den Hintergrunddienst an, sofort eine Erkennung durchzuführen.

## Feature-Flags

Standardmäßig werden keine umfangreichen Abhängigkeiten aktiviert, sodass `bbb` und der Kern `msync` TLS-frei und schlank bleiben:

- `doh`: RFC-8484-DoH-Auflösung, die [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) sowie den TLS-/Anfragesstack von `hio` einbindet;
- `dht`: BitTorrent-Mainline-DHT-Codierung und -Decodierung; in Kombination mit `doh` ermöglicht dies eine Online-Erkennung;
- `mirror`: IPv6-DHT-Coldstart über Spiegelserver, impliziert `doh` und `dht`;
- `netmon`: native Überwachung von Netzwerkereignissen über Linux `AF_NETLINK` / macOS `PF_ROUTE`; bei Nichtaktivierung wird auf Polling zurückgegriffen;
- `full`: alle oben genannten Flags.

STUN-Reflexion, Scannen lokaler Netzwerkschnittstellen, Konsensabstimmung und Konfigurationstypen stehen stets zur Verfügung.
