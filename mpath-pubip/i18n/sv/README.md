# Probning av publika dubbelstacksadresser och nätverkstopologi

`mpath-pubip` tillhandahåller asynkron dubbelstackad probning av publika IPv4-/IPv6-adresser för NAT-genomträngning med flera vägar, beteendeklassificering av STUN från flera källor, kallstart av BitTorrent IPv6 Mainline DHT samt plattformsoberoende övervakning för återanslutning vid avbrott.

Den separerar publika adresser för fysiska nätverksportar, virtuella adresser i överlagringsnät och privata adresser i lokala nät: upptäckt av publika adresser avgörs genom kvorumbaserad konsensusröstning från leverantörer med olika ASN, vilket förhindrar att en enskild nod förfalskar data; överlagringsnät identifierar automatiskt Tailscale / WireGuard / ZeroTier och exkluderar `docker`, `clash` samt `198.18.0.0/15`.

## Användning och gränssnitt

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Startar en bakgrundstjänst som övervakar publika adresser och systemets nätverksändringar
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Väntar på att den första dubbelstackade STUN- och BT-DHT-probningen ska uppnå kvorumbaserad konsensus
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

Dubbelstackad probnings- och keepalive-tjänst som körs i `hio`-händelseloopen:

- IPv4 och IPv6 probas parallellt; om en stack är otillgänglig blockerar den inte den andra;
- En hedge-racing-mekanism baserad på EWMA RTT och exponentiell nedkylning, med röstning grupperad per leverantör (`ConsensusTally`);
- Integrerar `PlatformNetMonitor` (Linux `AF_NETLINK`, macOS `PF_ROUTE` och plattformsoberoende pollningsfallback); vid ändringar i nätverksportar eller routing utlöses en uppdatering efter ett debounce-fönster.

### `DhtProber` och kallstart via spegel

Via [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) söks i första hand AAAA-poster för BitTorrents rotnoder hos DoH-tjänster som Alibaba och Tencent, och BEP 32-/BEP 42-förfrågningar med `"want": ["n4", "n6"]` skickas. Vid behov hämtas Ubuntus officiella `.torrent`-filer från speglar som Tsinghua TUNA och USTC, och det lokala DHT-nätet med låg latens kallstartas via IPv6-tracker och BT `PORT`-meddelanden.

### Läsning av ögonblicksbilder och replikering mellan kärnor

`current` tillhandahåller trådlokal, allokeringsfri läsning av den senaste ögonblicksbilden.

`replica_channel()` skapar en SPSC-kanal; `add_replica_tx(tx)` ansluter sändarsidan till tjänsten och skickar omedelbart en aktuell ögonblicksbild. `spawn_replica_listener(rx)` startar en spegelavlyssnare på en worker-kärna och gör det möjligt att dela publika ändpunkter utan mutex-lås eller atomvariabler.

`trigger_refresh()` begär att en probning omedelbart startas i bakgrunden.

## Funktionsflaggor

Tunga beroenden är inte aktiverade som standard, vilket gör att `bbb` och kärnan `msync` förblir utan TLS-beroenden och håller nere storleken:

- `doh`: RFC 8484 DoH-upplösning, som introducerar [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) och `hio`:s TLS-/förfrågningsstack;
- `dht`: kodning och avkodning för BitTorrent Mainline DHT; tillsammans med `doh` möjliggörs probning online;
- `mirror`: kallstart av IPv6 DHT via spegel, vilket implicit omfattar `doh` och `dht`;
- `netmon`: inbyggd övervakning av nätverkshändelser via Linux `AF_NETLINK` / macOS `PF_ROUTE`; om den inte är aktiverad används pollning som fallback;
- `full`: allt ovanstående.

STUN-reflektion, skanning av lokala nätverkskort, konsensusröstning och konfigurationstyper är alltid tillgängliga.
