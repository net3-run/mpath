# Detekcia verejných adries s dvojitým protokolovým stackom a topológie siete

`mpath-pubip` poskytuje asynchrónnu detekciu verejných adries IPv4 / IPv6 s dvojitým protokolovým stackom pre prekonávanie NAT pri viacerých cestách, klasifikáciu správania viacerých zdrojov STUN, studený štart BitTorrent IPv6 Mainline DHT a napriečplatformové počúvanie opätovného pripojenia po prerušení spojenia.

Oddeluje verejné adresy fyzických sieťových rozhraní, virtuálne adresy krycej siete a súkromné adresy lokálnej siete: verejnú detekciu realizuje konsenzuálne hlasovanie poskytovateľov s rôznymi ASN podľa požadovaného kvóra, čím sa zabráni falšovaniu zo strany jediného uzla; krycia sieť automaticky rozpoznáva Tailscale / WireGuard / ZeroTier a vylučuje `docker`, `clash` a `198.18.0.0/15`.

## Použitie a rozhrania

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Spustenie služby na pozadí, ktorá počúva zmeny verejných adries a sieťového nastavenia systému
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Čakanie, až prvá detekcia STUN s dvojitým protokolovým stackom a BT DHT dosiahne konsenzuálne kvórum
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

Služba detekcie s dvojitým protokolovým stackom a udržiavania spojenia bežiaca v eventovom cykle `hio`:

- IPv4 a IPv6 sa detegujú paralelne; keď je jeden protokolový stack nedostupný, druhý ho neblokuje;
- Protichodný pretekový mechanizmus založený na EWMA RTT a exponenciálnom chladení hlasuje podľa skupín poskytovateľov (`ConsensusTally`);
- Integruje `PlatformNetMonitor` (Linux `AF_NETLINK`, macOS `PF_ROUTE` a napriečplatformový rezervný mechanizmus periodického dopytovania); po zmene sieťového rozhrania alebo smerovania sa aktualizácia spustí po uplynutí časového okna na potlačenie chvebia.

### `DhtProber` a studený štart z zrkadiel

Pomocou [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) sa najprv vyhľadajú záznamy AAAA koreňových uzlov BitTorrent prostredníctvom DoH poskytovateľov, ako sú Alibaba a Tencent, a odošlú sa požiadavky BEP 32 / BEP 42 s `"want": ["n4", "n6"]`. V prípade potreby sa stiahnu oficiálne súbory `.torrent` distribúcie Ubuntu zo zrkadiel TUNA Univerzity Tsinghua a Čínskej akadémie vied a prostredníctvom IPv6 Tracker a správ BT `PORT` sa studeným štartom spustí lokálna sieť DHT s nízkou latenciou.

### Čítanie snímok a kopírovanie medzi jadrami

`current` poskytuje vlákno-lokálne čítanie najnovšej snímky bez alokácie pamäte.

`replica_channel()` vytvorí kanál SPSC; `add_replica_tx(tx)` pripojí odosielateľ k službe a okamžite odošle kópiu aktuálnej snímky. `spawn_replica_listener(rx)` spustí na pracovnom jadre zrkadlový počúvač, ktorý umožňuje zdieľať verejné koncové body bez mutexov alebo atómových premenných.

`trigger_refresh()` požiada pozadovú službu, aby okamžite spustila detekciu.

## Prepínače funkcií

Ťažké závislosti sú predvolne deaktivované, takže `bbb` a základný modul `msync` si zachovávajú bez-TLS veľkosť:

- `doh`: Rozbor DoH podľa RFC 8484, ktorý zavádza [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) a TLS/žiadostový stack `hio`;
- `dht`: Kódovanie a dekódovanie BitTorrent Mainline DHT, ktoré spolu s `doh` umožňuje online detekciu;
- `mirror`: Studený štart zrkadiel IPv6 DHT, ktorý implicitne zahŕňa `doh` a `dht`;
- `netmon`: Natívne počúvanie sieťových udalostí prostredníctvom Linux `AF_NETLINK` / macOS `PF_ROUTE`; pri deaktivácii sa prechádza na periodické dopytovanie;
- `full`: Všetky uvedené funkcie.

Reflexia STUN, skenovanie lokálnej sieťovej karty, konsenzuálne hlasovanie a typ konfigurácie sú vždy dostupné.
