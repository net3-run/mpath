# Dubbelstapel-openbare adresse en netwerktopologiedeteksie

`mpath-pubip` bied asinchrone dubbelstapel-openbare IPv4/IPv6-deteksie, multi-bron-STUN-gedragklassifisering, koue-opstart van BitTorrent IPv6 Mainline DHT en platformoorskrydende herverbindingsluister vir multi-pad-NAT-deurdringing.

Dit skei die openbare adres van die fisiese netwerkpoort, die virtuele adres van die oordekkingnetwerk en die private adres van die plaaslike netwerk: openbare-adresontdekking word deur verskaffers met verskillende ASN's volgens 'n kworumkonsensus gestem, wat vervalsing deur 'n enkele nodus voorkom; die oordekkingnetwerk identifiseer outomaties Tailscale/WireGuard/ZeroTier en sluit `docker`, `clash` en `198.18.0.0/15` uit.

## Gebruik en koppelvlakke

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Begin die agtergronddiens wat openbare adresse en veranderinge in die stelselnetwerk dop
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Wag totdat die eerste dubbelstapel-STUN- en BT-DHT-deteksie 'n kworumkonsensus bereik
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

Dubbelstapel-deteksie- en lewensdiens wat in die `hio`-gebeurtenislus loop:

- IPv4 en IPv6 word elk gelyktydig getoets; wanneer een stapel onbeskikbaar is, blokkeer dit nie die ander nie;
- 'n Wedloopvermyder gebaseer op EWMA-RTT en eksponensiële afkoeling, met stemme wat per verskaffer gegroepeer word (`ConsensusTally`);
- Integreer `PlatformNetMonitor` (Linux `AF_NETLINK`, macOS `PF_ROUTE` en 'n platformoorskrydende opname-terugval); 'n opfrissing word ná 'n netwerkpoort- of roete-verandering deur 'n ontrillingsvenster geaktiveer.

### `DhtProber` en koue-opstart van spiegels

Via [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) word die AAAA-rekords van BitTorrent-wortelknope soos Alibaba en Tencent eers deur DoH opgesoek, waarna BEP 32/BEP 42-versoeke met `"want": ["n4", "n6"]` gestuur word. Indien nodig word die amptelike Ubuntu-`.torrent`-lêers van die Tsinghua TUNA- en Chinese Universiteit van Wetenskap en Tegnologie-spiegels afgelaai, en die plaaslike DHT-netwerk met lae vertraging word deur IPv6-trackers en BT-`PORT`-berigte koue-opgestart.

### Snapskootlees en kopieëring tussen kerne

`current` bied draadlokale lees toegang tot die jongste snapskoot, sonder toewysing.

`replica_channel()` skep 'n SPSC-kanaal; `add_replica_tx(tx)` koppel die sendende kant aan die diens en stuur onmiddellik 'n kopie van die huidige snapskoot. `spawn_replica_listener(rx)` begin 'n spieëlluisteraar op die werkerkern en deel openbare eindpunte sonder om op wedstrydslote of atomiese veranderlikes staat te maak.

`trigger_refresh()` versoek die agtergrond om onmiddellik 'n deteksie te begin.

## Kenmerkskakelaars

Swaar afhanklikhede word standaard nie geaktiveer nie; gevolglik bly `bbb` en die kern `msync` sonder TLS-omvang:

- `doh`: RFC 8484 DoH-ontleding, wat [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) en die TLS-/versoekstapel van `hio` invoer;
- `dht`: BitTorrent Mainline DHT-kodering en -ontkodering; saam met `doh` kan dit aanlyn detekteer;
- `mirror`: Koue-opstart van IPv6-DHT-spiegels, wat `doh` en `dht` implisiet insluit;
- `netmon`: Inheemse netwerkevenementluister vir Linux `AF_NETLINK`/macOS `PF_ROUTE`; wanneer dit nie geaktiveer is nie, word opname as terugval gebruik;
- `full`: Al die bogenoemde.

STUN-reflectie, skandering van plaaslike netwerkkaarte, konsensustelling en konfigurasietipes is altyd beskikbaar.
