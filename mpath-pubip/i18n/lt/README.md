# Dviejų krūvų viešųjų adresų ir tinklo topologijos aptikimas

`mpath-pubip` – asinchroninis dviejų krūvų viešųjų IPv4 / IPv6 adresų aptikimas, kelių šaltinių STUN elgsenos klasifikavimas, BitTorrent IPv6 Mainline DHT šaltasis paleidimas ir tarpplatforminio ryšio nutraukimo bei persijungimo stebėjimas, skirtas kelių kelių NAT apėjimui.

Jis atskiria fizinių tinklo sąsajų viešuosius adresus, viršutinklinius virtualius adresus ir vietinio tinklo privačius adresus: viešųjų adresų aptikimą vykdo kelių skirtingų ASN teikėjų kvalifikuotos daugumos balsavimas, kad vienas mazgas negalėtų suklastoti duomenų; viršutinklis automatiškai atpažįsta Tailscale / WireGuard / ZeroTier ir atmeta `docker`, `clash` bei `198.18.0.0/15`.

## Naudojimas ir sąsajos

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Paleidžia foninio viešųjų adresų ir sistemos tinklo pokyčių stebėjimo paslaugos
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Laukia, kol pirmasis dviejų krūvų STUN ir BT DHT aptikimas pasieks kvalifikuotos daugumos sutarimą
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

Dviejų krūvų aptikimo ir veiklos palaikymo paslauga, veikianti `hio` įvykių kilpoje:

- IPv4 ir IPv6 aptikimai vykdomi lygiagrečiai, todėl vienos krūvos nepasiekiamumas neužblokuoja kitos;
- Remiantis EWMA RTT ir eksponentiniu vėsinimu veikiantis hedging mechanizmas, balsai grupuojami pagal teikėjus (`ConsensusTally`);
- Integruotas `PlatformNetMonitor` (Linux `AF_NETLINK`, macOS `PF_ROUTE` ir tarpplatforminis apklausos atsarginis variantas); po tinklo sąsajos arba maršruto pokyčio, pasibaigus stabilizavimo langui, suaktyvinamas atnaujinimas.

### `DhtProber` ir atvaizdo šaltasis paleidimas

Naudodamas [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) pirmiausia užklausomos „Alibaba“, „Tencent“ ir kitų DoH serverių BitTorrent šakos mazgų AAAA įrašai, taip pat siunčiamos BEP 32 / BEP 42 užklausos su `"want": ["n4", "n6"]`. Prireikus atsiunčiami oficialūs „Tsinghua TUNA“ ir Kinijos mokslo ir technologijų universiteto atvaizdų Ubuntu `.torrent` failai, o per IPv6 Tracker ir BT `PORT` pranešimus šaltai paleidžiamas vietinis mažos delsos DHT tinklas.

### Momentinių nuotraukų skaitymas ir kopijavimas tarp branduolių

`current` suteikia gijiniams skirtą naujausios momentinės nuotraukos skaitymą be atminties skyrimo.

`replica_channel()` sukuria SPSC kanalą; `add_replica_tx(tx)` prijungia siuntėją prie paslaugos ir nedelsiant nusiunčia dabartinės momentinės nuotraukos kopiją. `spawn_replica_listener(rx)` darbinio branduolio gijoje paleidžia atvaizdo stebėtoją, todėl viešuosius galinius taškus galima bendrinti nenaudojant tarpusavio blokavimo ar atominių kintamųjų.

`trigger_refresh()` paprašo foninio proceso nedelsiant pradėti aptikimą.

## Funkcijų jungikliai

Pagal nutylėjimą sunkiosios priklausomybės neįjungiamos, todėl `bbb` ir pagrindinis `msync` neįgyja TLS apimties:

- `doh`: RFC 8484 DoH adresų analizė, įtraukianti [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) ir `hio` TLS / užklausų krūvas;
- `dht`: BitTorrent Mainline DHT kodavimas ir dekodavimas; kartu su `doh` leidžia atlikti aptikimą internete;
- `mirror`: IPv6 DHT atvaizdo šaltasis paleidimas; numanomas `doh` ir `dht`;
- `netmon`: natyvinis Linux `AF_NETLINK` / macOS `PF_ROUTE` tinklo įvykių stebėjimas; neįjungus – naudojama apklausa;
- `full`: visos pirmiau nurodytos funkcijos.

STUN atspindys, vietinių tinklo plokščių nuskaitymas, kvalifikuotos daugumos balsavimas ir konfigūracijos tipai visada prieinami.
