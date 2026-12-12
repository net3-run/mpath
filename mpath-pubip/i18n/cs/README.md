# Detekce veřejných adres s duálním zásobníkem a topologie sítě

`mpath-pubip` poskytuje asynchronní detekci veřejných IPv4 / IPv6 adres s duálním zásobníkem pro NAT traversal s více cestami, klasifikaci chování více zdrojů STUN, studený start BitTorrent IPv6 Mainline DHT a napříčplatformní monitorování opětovného připojení.

Odděluje veřejné adresy fyzických síťových rozhraní, virtuální adresy překryvné sítě a soukromé adresy místní sítě: zjišťování veřejných adres provádějí poskytovatelé s různými ASN na základě konsenzu stanoveného kvóra, čímž se zabraňuje falšování ze strany jediného uzlu; překryvná síť automaticky rozpoznává Tailscale / WireGuard / ZeroTier a vylučuje `docker`, `clash` a `198.18.0.0/15`.

## Použití a rozhraní

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Spuštění pozadí služby pro monitorování veřejných IP adres a změn systémové sítě
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Čekání, až první detekce duálního zásobníku STUN a BT DHT dosáhne konsenzu stanoveného kvóra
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

Služba detekce a udržování aktivity s duálním zásobníkem běžící v událostní smyčce `hio`:

- IPv4 a IPv6 provádějí detekci souběžně; při nedostupnosti jednoho zásobníku se druhý neblokuje;
- Protiběžný závodník založený na EWMA RTT a exponenciálním chlazení, který hlasuje podle skupin poskytovatelů (`ConsensusTally`);
- Integrace `PlatformNetMonitor` (Linux `AF_NETLINK`, macOS `PF_ROUTE` a napříčplatformní fallback pomocí polling); po změně síťového rozhraní nebo směrování se aktualizace spustí po uplynutí debounce okna.

### `DhtProber` a studený start z mirrorů

Přes [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) se prioritně dotýkají AAAA záznamů kořenových uzlů BitTorrent u DoH poskytovatelů, jako jsou Alibaba a Tencent, a odesílají požadavky BEP 32 / BEP 42 s `"want": ["n4", "n6"]`. V případě potřeby se stáhnou oficiální Ubuntu `.torrent` z mirrorů TUNA (Univerzita Tsinghua) a Univerzity vědy a technologie v Číně a prostřednictvím IPv6 trackeru a BT zpráv `PORT` se studeně spustí místní DHT síť s nízkou latencí.

### Čtení snímků a replikace mezi jádry

`current` poskytuje vlákno-lokální čtení nejnovějšího snímku bez alokace.

`replica_channel()` vytvoří kanál SPSC; `add_replica_tx(tx)` připojí odesílač ke službě a okamžitě pošle kopii aktuálního snímku. `spawn_replica_listener(rx)` spustí na pracovním jádře monitorovací proces pro repliku a umožňuje sdílet veřejné koncové body bez mutexů či atomických proměnných.

`trigger_refresh()` požaduje, aby pozadí okamžitě zahájilo detekci.

## Přepínače funkcí

Výchozí konfigurace neaktivuje náročné závislosti, takže `bbb` a jádro `msync` zůstávají bez TLS a mají malou velikost:

- `doh`: Rozbor DoH podle RFC 8484, zahrnuje [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) a TLS/žádostový stack `hio`;
- `dht`: Kódování a dekódování BitTorrent Mainline DHT; ve spojení s `doh` umožňuje online detekci;
- `mirror`: Studený start mirrorů IPv6 DHT, implicitně zahrnuje `doh` a `dht`;
- `netmon`: Nativní monitorování síťových událostí přes Linux `AF_NETLINK` / macOS `PF_ROUTE`; při deaktivaci se přechází na polling;
- `full`: Všechny výše uvedené funkce.

STUN reflexe, skenování místních síťových karet, konsenzuální hlasování a typy konfigurace jsou vždy dostupné.
