# Otkrivanje javnih adresa s dvostrukim stekom i topologije mreže

`mpath-pubip` pruža asinkrono otkrivanje javnih adresa IPv4 / IPv6 s dvostrukim stekom za probijanje NAT-a u višestrukim putanjama, klasifikaciju ponašanja višestrukih izvora STUN-a, hladno pokretanje BitTorrent IPv6 Mainline DHT-a te praćenje ponovnog povezivanja nakon prekida veze na različitim platformama.

Razdvaja javne adrese fizičkih mrežnih sučelja, virtualne adrese prekrivne mreže i privatne adrese lokalne mreže: otkrivanje javnih adresa provodi više pružatelja iz različitih ASN-ova glasovanjem na temelju propisane većine, čime se sprječava krivotvorenje pojedinačnih čvorova; prekrivna mreža automatski prepoznaje Tailscale / WireGuard / ZeroTier te izuzima `docker`, `clash` i `198.18.0.0/15`.

## Upotreba i sučelja

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Pokretanje pozadinske usluge za praćenje javnih adresa i promjena mrežnog sustava
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Čekanje da prvotno otkrivanje STUN-a s dvostrukim stekom i BT DHT-a postigne konsenzus propisane većine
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

Usluga za otkrivanje s dvostrukim stekom i održavanje aktivnosti koja se izvršava u `hio` petlji događaja:

- IPv4 i IPv6 provode istodobna otkrivanja, a nedostupnost jednog steka ne blokira drugi;
- Konkurentski utkač temeljen na EWMA RTT-u i eksponencijalnom hlađenju, glasovanje po grupama pružatelja (`ConsensusTally`);
- Integrira `PlatformNetMonitor` (Linux `AF_NETLINK`, macOS `PF_ROUTE` i platformski povratni mehanizam s periodičnim ispitivanjem); nakon promjene mrežnog sučelja ili rutiranja osvježavanje se pokreće nakon razdoblja stabilizacije.

### `DhtProber` i hladno pokretanje ogledala

Preko [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) najprije se upituju AAAA zapisi korijenskih čvorova BitTorrenta putem DoH pružatelja kao što su Alibaba i Tencent, a zatim se šalju BEP 32 / BEP 42 zahtjevi s `"want": ["n4", "n6"]`. Ako je potrebno, preuzimaju se službene Ubuntu `.torrent` datoteke s ogledala TUNA s Univerziteta Tsinghua i Univerziteta znanosti i tehnologije Kine te se putem IPv6 Trackera i BT poruka `PORT` hladno pokreće lokalna DHT mreža s niskim kašnjenjem.

### Čitanje snimaka i kopiranje između jezgri

`current` pruža čitanje najnovijeg snimka koje je lokalno po vlaknu i ne zahtijeva dodjelu memorije.

`replica_channel()` stvara SPSC kanal; `add_replica_tx(tx)` povezuje predajnik s uslugom i odmah šalje kopiju trenutačnog snimka. `spawn_replica_listener(rx)` pokreće ogledalni čuvar na radnoj jezgri, omogućujući dijeljenje javnih krajnjih točaka bez mutexa ili atomskih varijabli.

`trigger_refresh()` zahtijeva da pozadinski proces odmah pokrene otkrivanje.

## Prekidači značajki

Teške ovisnosti zadano nisu uključene, pa `bbb` i temeljna `msync` ostaju bez TLS-a i manjeg opsega:

- `doh`: rješavanje DoH-a prema RFC 8484, koje uvodi [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) te TLS/zahtjevni stek iz `hio`;
- `dht`: kodiranje i dekodiranje BitTorrent Mainline DHT-a, koje se uz `doh` može upotrebljavati za otkrivanje putem mreže;
- `mirror`: hladno pokretanje IPv6 DHT ogledala, koje implicitno uključuje `doh` i `dht`;
- `netmon`: izvorno praćenje mrežnih događaja putem Linux `AF_NETLINK` / macOS `PF_ROUTE`; ako nije uključeno, koristi se periodično ispitivanje;
- `full`: sve navedene značajke.

STUN refleksija, skeniranje lokalnih mrežnih kartica, glasovanje na temelju konsenzusa i tipovi konfiguracije uvijek su dostupni.
