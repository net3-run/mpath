# Bi-stackeko IP publiko helbideak eta sare-topologiaren detekzioa

`mpath-pubip`-ek anitz-bide NAT zeharkatzearentzat bi-stackeko IPv4 / IPv6 IP publikoen detekzio asinkronoa, iturri anitzeko STUN portaeren sailkapena, BitTorrent IPv6 Mainline DHT-aren hot-starta eta plataformen arteko konexio-hausturen berreskuratze-entzuna eskaintzen ditu.

Banatzen ditu sare-ataletako IP publiko helbideak, gaineko sareetako helbide birtualeak eta LANeko IP pribatu helbideak: IP publikoen aurkikuntza ASN desberdinetako hainbat hornitzailek kuorumaren arabera bozkatuz egiten da, nodo bakar batek faltsutzea saihesteko; gaineko sareak automatikoki identifikatzen dituzte Tailscale / WireGuard / ZeroTier, eta baztertzen dituzte `docker`, `clash` eta `198.18.0.0/15`.

## Erabilera eta interfazeak

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Abiarazi atzeko planoan IP publiko helbideen eta sistemako sare-aldaketen entzule-zerbitzua
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Itxaron lehen bi-stackeko STUN eta BT DHT detekzioek kuorumaren adostasuna lortzen duten artean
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

`hio` gertaera-zikloan abiatzen den bi-stackeko detekzio- eta bizirik mantentze-zerbitzua:

- IPv4 eta IPv6 aldi berean detektatzen dituz; stack bakar bat erabilgarri ez dagoenean, elkarri ez diote oztoporik egiten;
- EWMA RTT-n eta hozte esponentzialan oinarritutako lasterketa-antagonizatzailea, hornitzailearen arabera taldekatutako bozkak (`ConsensusTally`);
- Integratua `PlatformNetMonitor` (Linuxeko `AF_NETLINK`, macOS-eko `PF_ROUTE` eta plataformen arteko erregelapeneko atzera-egitea); sare-atala edo bideratzailea aldatzen denean, debouncing-leiho baten ostean freskatzea pizten du.

### `DhtProber` eta ispiluen hot-starta

[mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) bidez lehentasunez kontsultatzen ditu Alibaba, Tencent eta besteen DoH-ko BitTorrent erro-nodoen AAAA erregistroak, eta `"want": ["n4", "n6"]` duen BEP 32 / BEP 42 eskaera bat bidaltzen du. Beharrezkoa denean, Tsinghua TUNA-ren eta USTC-ren ispiluetatik Ubuntu-ren `.torrent` ofizialak deskargatzen ditu, IPv6 Tracker-en eta BT-ko `PORT` mezuen bidez bertako latentsia baxuko DHT sarearen hot-starta egiteko.

### Irudi-argazkiaren irakurketa eta nukleoen artean kopiatzea

`current`-ek hari bakoitzeko, zer esleipenik gabe, azken irudi-argazkiaren irakurketa eskaintzen du.

`replica_channel()`-ek SPSC kanal bat sortzen du; `add_replica_tx(tx)`-ek bidaltzailea zerbitzura muntatzen du eta berehala uneko irudi-argazkiaren kopia bat bidaltzen du. `spawn_replica_listener(rx)`-ek lanezko nukleoan entzule-irudia abiarazten du, elkarrekiko bazterketarik edo aldagai atomikorik behar gabe IP publiko muturrak partekatzeko.

`trigger_refresh()`-ek atzeko planoa berehala detekzio bat egitera eskatzen du.

## Ezaugarrien etengailuak

Lehenetsiz, ez da mende astunnenik aktibatzen; `bbb` eta oinarrizko `msync` TLS gabeko tamainan mantentzen dira:

- `doh`: RFC 8484 DoH ebazpena; [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) eta `hio`ren TLS/eskaera-stacka ekartzen du;
- `dht`: BitTorrent Mainline DHT-ren kodetzea eta deskodetzea; `doh`-rekin batera linean detekta daiteke;
- `mirror`: IPv6 DHT-ispiluaren hot-starta; `doh` eta `dht` barne hartzen ditu;
- `netmon`: Linuxeko `AF_NETLINK` / macOSko `PF_ROUTE` bidezko jatorrizko sare-gertaeren entzundaketa; aktibatuta ez badago, polizara itzultzen da;
- `full`: Aurreko guztia.

STUN islapena, tokiko sare-kartaren eskaneatzea, adostasun-bozketak eta konfigurazio-motak beti erabilgarri daude.
