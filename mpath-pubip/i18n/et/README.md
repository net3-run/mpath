# Kahekihiline avaliku IP-aadressi ja võrgutopoloogia tuvastamine

`mpath-pubip` pakub mitmepordilise NAT-i läbimurdmiseks asünkroonset kahekihilist avaliku IPv4 / IPv6 tuvastamist, mitmeallikalist STUN-i käitumisklassifikatsiooni, BitTorrenti IPv6 Mainline DHT külmlaadimist ja platvormidevahelist katke ning ühenduse taastamise jälgimist.

See eraldab füüsilise võrgupordi avaliku aadressi, ülekattevõrgu virtuaalse aadressi ja lokaalvõrgu privaataadressi: avalike aadresside avastamisel hääletavad mitu erineva ASN-i teenusepakkujat kvorumipõhise konsensusega, et vältida ühe sõlme võltsimist; ülekattevõrk tuvastab automaatselt Tailscale / WireGuard / ZeroTier ning välistab `docker`, `clash` ja `198.18.0.0/15`.

## Kasutamine ja liidesed

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Käivitab taustal avaliku IP-aadressi ja süsteemi võrgumuutuste jälgimisteenuse
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Ootab, kuni esimene kahekihiline STUN-i ja BT DHT tuvastus saavutab kvorumipõhise konsensuse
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

`hio` sündmussilmas töötav kahekihiline tuvastus- ja akti

- IPv4 ja IPv6 avastavad paralleelselt; ühe protokollilaadi saadamatusel ei blokeeri need teineteist;
- EWMA RTT-le ja eksponentsiaalse jahtumisperioodile põhinev hedgeeriv võidusõitja, hääletamine teenusepakkujate kaupa (`ConsensusTally`);
- Integreeritud `PlatformNetMonitor` (Linuxi `AF_NETLINK`, macOS-i `PF_ROUTE` ning platvormidevaheline pollingu varulahendus), mis pärast võrguliini või marsruudi muutumist käivitab värskenduse damburiakna järel.

### `DhtProber` ja peeglite külmlaadimine

[mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) kaudu päritakse esmajoones Alibabalt, Tencentilt jm DoH-teenustelt BitTorrenti juursõlmede AAAA-kirjed ning saadetakse BEP 32 / BEP 42 päringud, millel on `"want": ["n4", "n6"]`. Vajadusel laaditakse alla Tsinghua TUNA ja USTC peeglite ametlikud Ubuntu `.torrent`-failid ning algustatakse IPv6 Trackeri ja BT `PORT`-sõnumite kaudu kohaliku madala viivitusega DHT-võrgu külmlaadimine.

### Hetktõmmise lugemine ja tuumadevaheline kopeerimine

`current` pakub lõigakohalist, nulli-eraldusteta uusima hetktõmmise lugemist.

`replica_channel()` loob SPSC-kanali; `add_replica_tx(tx)` lisab saatja teenusele ja lükkab kohe edasi ühe praeguse hetktõmmise. `spawn_replica_listener(rx)` käivitab töötuumas peegli jälgija, võimaldades avalikke lõppepunti jagada ilma vastastikuse väljajagamise või atomiliste muutujateta.

`trigger_refresh()` palub taustal viivitamata käivitada ühe avastuse.

## Funktsioonilülitid

Vaikimisi rasked sõltuvused ei ole lubatud, mistõttu `bbb` ja põhi `msync` säilitavad TLS-vaba mahu:

- `doh`: RFC 8484 DoH-i lahendamine, kaasates [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) ja `hio` TLS-/päringukompleksi;
- `dht`: BitTorrent Mainline DHT-i kodeerimine ja dekodeerimine, koos `doh`-ga võimaldab veebipõhist avastamist;
- `mirror`: IPv6 DHT-i peegli külmlaadimine, eeldab `doh`-d ja `dht`-d;
- `netmon`: Linuxi `AF_NETLINK` / macOS-i `PF_ROUTE` natiivne võrgusündmuste jälgimine, lubamata korral tagasi pollingule;
- `full`: kõik eelnevad.

STUN-i peegeldus, kohalike võrgukaartide skaneerimine, konsensuslik hääletus ja konfiguratsioonitüübid on alati saadaval.
