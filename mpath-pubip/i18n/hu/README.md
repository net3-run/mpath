# Kétpetéjű nyilvános IP-címek és hálózati topológia-érzékelés

Az `mpath-pubip` aszinkron kétpetéjű nyilvános IPv4 / IPv6-érzékelést, többforrású STUN-viselkedés-kategorizálást, BitTorrent IPv6 Mainline DHT-hidegindítást és platformokon átívelő szakadás-újracsatolási figyelést biztosít a többutas NAT-átjárás számára.

Szétválasztja a fizikai hálózati portok nyilvános címeit, a fedőhálózat virtuális címeit és a helyi hálózat magáncímeit: a nyilvános címek felderítését több, különböző ASN-hoz tartozó szolgáltató szavazása dönti el törvényes többséggel, így egyetlen csomópont sem hamisíthatja meg az eredményt; a fedőhálózat automatikusan felismeri a Tailscale-t, a WireGuardot és a ZeroTier-t, továbbá kizárja a `docker`, a `clash` és a `198.18.0.0/15` hálózatokat.

## Használat és interfészek

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // A háttérben futó nyilvános IP-cím- és rendszerhálózati-változásfigyelő szolgáltatás indítása
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Várakozás az első kétpetéjű STUN- és BT-DHT-érzékelés törvényes többségű konszenzusára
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

A `hio` eseményhurokban futó kétpetéjű érzékelő és aktivitástartó szolgáltatás:

- IPv4- és IPv6-érzékelés egyidejűleg fut, és az egyik pete elérhetetlensége nem akadályozza a másikat;
- EWMA-RTT- és exponenciális hűtési mechanizmuson alapuló ellensúlyozó versenyvezérlő, amely szolgáltatócsoportonként szavaz (`ConsensusTally`);
- `PlatformNetMonitor`-integráció (Linux `AF_NETLINK`, macOS `PF_ROUTE`, valamint platformokon átívelő lekérdezési visszalépés), amely hálózati port- vagy útváltozás után egy rázkódásmentesítési időablakot követően frissítést indít.

### `DhtProber` és tükörképes hidegindítás

A [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) segítségével elsődlegesen lekérdezi az Alibaba, a Tencent és más szolgáltatók DoH-alapú BitTorrent-gyökércsomópontjainak AAAA-nyilvántartásait, majd `"want": ["n4", "n6"]` paraméterű BEP 32 / BEP 42-kéréseket küld. Szükség esetén lekéri a Tsinghua TUNA és a Kínai Tudományegyetem tükörszervereiről az Ubuntu hivatalos `.torrent` fájljait, majd IPv6 Tracker-eken és BT `PORT`-csomagokon keresztül hidegen indítja el a helyi, alacsony késleltetésű DHT-hálózatot.

### Pillanatkép-olvasás és magok közötti replikálás

A `current` szálspecifikus, nullaköltségű olvasást biztosít a legfrissebb pillanatképhez.

A `replica_channel()` SPSC-csatornát hoz létre; az `add_replica_tx(tx)` a küldőt a szolgáltatáshoz csatolja, és azonnal továbbít egy példányt a jelenlegi pillanatképből. A `spawn_replica_listener(rx)` worker-magon indít tükörfigyelőt, így nyilvános végpontok kölcsönös kizárás vagy atomi

`trigger_refresh()` kérésére a háttér azonnal elindít egy próbat.

## Jellemzőkapcsolók

Alapértelmezés szerint a nehéz függőségek nem engedélyezettek, így a `bbb` és a központi `msync` TLS-től mentes méretét őrzi:

- `doh`: RFC 8484 szerinti DoH-felbontás; bevezeti az [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) és a `hio` TLS- és kérelmi stackét;
- `dht`: BitTorrent Mainline DHT kódolása és kódfejtése, a `doh`-val együtt online felderítést tesz lehetővé;
- `mirror`: IPv6 DHT-tükör hideg indítása, implicit módon a `doh`-t és a `dht`-t is magában foglalja;
- `netmon`: natív hálózati eseményfigyelés Linux `AF_NETLINK` / macOS `PF_ROUTE` alapokon; nem engedélyezve esetén lekérdezésre (polling) esik vissza;
- `full`: a fentiek mindegyike.

A STUN-visszaverés, a helyi hálózati kártyák pásztázása, a konszenzusos szavazás és a konfigurációtípusok mindig elérhetők.
