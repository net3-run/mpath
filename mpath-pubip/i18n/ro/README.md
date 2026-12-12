# Detectarea adreselor publice cu stivă dublă și a topologiei rețelei

`mpath-pubip` oferă detectare asincronă a adreselor publice IPv4 / IPv6 cu stivă dublă pentru traversarea NAT multi-cale, clasificarea comportamentului STUN multi-sursă, pornire la rece a DHT Mainline IPv6 pentru BitTorrent și monitorizare a reconectării după deconectare pe mai multe platforme.

Acesta separă adresele publice ale interfețelor fizice, adresele virtuale ale rețelei de acoperire și adresele private din rețeaua locală: descoperirea adreselor publice se realizează prin vot de consens cu un număr legal de participanți, din partea unor furnizori cu ASN-uri diferite, pentru a preveni falsificarea de către un singur nod; rețeaua de acoperire identifică automat Tailscale / WireGuard / ZeroTier și exclude `docker`, `clash` și `198.18.0.0/15`.

## Utilizare și interfețe

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Pornirea serviciului de fundal pentru monitorizarea adreselor publice și a modificărilor rețelei sistemului
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Așteptarea ca prima detectare STUN cu stivă dublă și BT DHT să atingă consensul cu numărul legal de participanți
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

Serviciul de detectare cu stivă dublă și menținere a activității, rulat în bucla de evenimente `hio`:

- Detectarea concurentă pentru IPv4 și IPv6, fără blocare reciprocă atunci când o singură stivă este indisponibilă;
- Un mecanism de cursă compensatorie bazat pe EWMA RTT și răcire exponențială, cu voturi grupate pe furnizori (`ConsensusTally`);
- Integrare cu `PlatformNetMonitor` (`AF_NETLINK` pe Linux, `PF_ROUTE` pe macOS și fallback la interogare periodică multi-platformă), care declanșează o reîmprospătare după o fereastră de debounce, în cazul modificărilor interfețelor de rețea sau ale rutării.

### `DhtProber` și pornirea la rece a imaginilor

Prin [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh), se interoghează prioritar înregistrările AAAA ale nodurilor rădăcină BitTorrent prin DoH de la Alibaba, Tencent etc., și se trimit cereri BEP 32 / BEP 42 cu `"want": ["n4", "n6"]`. La nevoie, se descarcă fișierele `.torrent` oficiale Ubuntu de la imaginile TUNA de la Tsinghua și de la Universitatea de Știință și Tehnologie din China, pornind la rece rețeaua DHT locală cu latență redusă prin tracker IPv6 și mesaje BT `PORT`.

### Citirea instantaneelor și replicarea între nuclee

`current` oferă citirea instantaneului cel mai recent, pe fir de execuție, fără alocări.

`replica_channel()` creează un canal SPSC; `add_replica_tx(tx)` atașează expeditorul la serviciu și trimite imediat o copie a instantaneului curent. `spawn_replica_listener(rx)` pornește un ascultător de replici pe un nucleu worker, permițând partajarea endpoint-urilor publice fără a depinde de mutex-uri sau variabile atomice.

`trigger_refresh()` solicită serviciului de fundal să inițieze imediat o nouă detectare.

## Comutatoare de funcționalități

În mod implicit, dependențele grele nu sunt activate, astfel încât `bbb` și nucleul `msync` rămân fără TLS și cu dimensiune redusă:

- `doh`: rezoluție DoH conform RFC 8484, care introduce [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) și stiva TLS/cereri din `hio`;
- `dht`: codificare/decodare BitTorrent Mainline DHT, care, împreună cu `doh`, permite detectarea online;
- `mirror`: pornire la rece a imaginilor DHT IPv6, implicând `doh` și `dht`;
- `netmon`: monitorizare nativă a evenimentelor de rețea prin `AF_NETLINK` pe Linux / `PF_ROUTE` pe macOS; dacă nu este activată, se revine la interogare periodică;
- `full`: toate cele de mai sus.

Reflecția STUN, scanarea interfețelor de rețea locale, votul de consens și tipurile de configurare sunt întotdeauna disponibile.
