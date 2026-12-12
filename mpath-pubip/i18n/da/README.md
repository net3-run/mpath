# Adresser i begge IP-stacke og kortlægning af netværkstopologi

`mpath-pubip` tilbyder asynkron opdagelse af offentlige IPv4- og IPv6-adresser via NAT-gennemtrængning med flere stier, klassificering af STUN-adfærd fra flere kilder, koldstart af BitTorrent IPv6 Mainline DHT samt platformsoverskridende overvågning af genopretning efter forbindelsesafbrydelser.

Den adskiller offentlige adresser på fysiske netværksgrænseflader, virtuelle adresser i overlay-netværk og private LAN-adresser: opdagelse af offentlige adresser baseres på konsensusafstemning blandt udbydere med forskellige ASN'er, så ingen enkelt node kan forfalske resultaterne; overlay-netværk identificerer automatisk Tailscale / WireGuard / ZeroTier og udelader `docker`, `clash` samt `198.18.0.0/15`.

## Brug og grænseflader

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Start tjenesten, der overvåger offentlige adresser i baggrunden samt ændringer i systemets netværk
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Vent, indtil den første STUN-opdagelse i begge IP-stacke og BT DHT har opnået konsensus blandt et lovligt antal deltagere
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

Tjenesten til opdagelse i begge IP-stacke og vedligeholdelse af forbindelsen køres i `hio`-eventloop'en:

- IPv4 og IPv6 udfører opdagelsesforespørgsler parallelt, så problemer med den ene IP-stak ikke blokerer den anden;
- En konkurrencestyret mekanisme baseret på EWMA-RTT og eksponentiel nedkøling grupperer afstemninger efter udbyder (`ConsensusTally`);
- Integrerer `PlatformNetMonitor` (Linux `AF_NETLINK`, macOS `PF_ROUTE` samt platformsoverskridende polling-fallback), som udløser en opdatering efter en debounce-tidsperiode, når en netværksgrænseflade eller rute ændres.

### `DhtProber` og koldstart via spejle

Via [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) forespørges AAAA-poster for BitTorrent-rodnoder først gennem DoH-udbydere som Alibaba og Tencent, hvorefter der sendes BEP 32-/BEP 42-forespørgsler med `"want": ["n4", "n6"]`. Ved behov hentes officielle Ubuntu-.torrent-filer fra spejle som Tsinghua TUNA og University of Science and Technology of China, hvorefter det lokale DHT-netværk med lav latenstid koldstartes via IPv6-trackere og BT `PORT`-meddelelser.

### Læsning af snapshots og kopiering mellem kerner

`current` giver trådlokale læsninger af det seneste snapshot uden allokering.

`replica_channel()` opretter en SPSC-kanal; `add_replica_tx(tx)` knytter afsenderen til tjenesten og sender straks en kopi af det aktuelle snapshot. `spawn_replica_listener(rx)` starter en spejl-lytter på en workerkerne, så offentlige endepunkter kan deles uden mutex-låse eller atomære variabler.

`trigger_refresh()` anmoder om, at der straks udløses en opdagelsesrunde i baggrunden.

## Funktionssvitsere

Tunge afhængigheder er som standard ikke aktiverede, så `bbb` og kernen `msync` bevarer deres TLS-frie størrelse:

- `doh`: RFC 8484 DoH-resolvering, som introducerer [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) samt TLS-/forespørgselsstakken i `hio`;
- `dht`: BitTorrent Mainline DHT kodning og afkodning, som sammen med `doh` muliggør opdagelse online;
- `mirror`: Koldstart af IPv6 DHT via spejle, hvilket implicit inkluderer `doh` og `dht`;
- `netmon`: Native netværkshændelsesovervågning via Linux `AF_NETLINK` / macOS `PF_ROUTE`; hvis den ikke er aktiveret, falder systemet tilbage på polling;
- `full`: Alle ovenstående funktioner.

STUN-refleksion, scanning af lokale netværkskort, konsensusafstemning og konfigurationstyper er altid tilgængelige.
