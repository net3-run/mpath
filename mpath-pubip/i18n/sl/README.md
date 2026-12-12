# Odkrivanje javnih naslovov dvojnega sklada in omrežne topologije

`mpath-pubip` zagotavlja asinhrono odkrivanje javnih naslovov IPv4 / IPv6 dvojnega sklada za večpotni preboj NAT, razvrščanje vedenja STUN iz več virov, hladni zagon BitTorrent IPv6 Mainline DHT in večplatformsko poslušanje prekinitev ter ponovnih povezav.

Ločuje javne naslove fizičnih omrežnih vmesnikov, navidezne naslove prekrivnega omrežja in zasebne naslove lokalnega omrežja: odkrivanje javnih naslovov poteka z glasovanjem ponudnikov z različnimi ASN po kvorumskem soglasju, s čimer se prepreči ponarejanje enega vozlišča; prekrivno omrežje samodejno prepozna Tailscale / WireGuard / ZeroTier in izloči `docker`, `clash` ter `198.18.0.0/15`.

## Uporaba in vmesniki

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Zaženi ozadno storitev za spremljanje javnih naslovov in sprememb sistemskega omrežja
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Počakaj, da prvo odkrivanje STUN in BT DHT dvojnega sklada doseže kvorumsko soglasje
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

Storitev odkrivanja in ohranjanja povezave dvojnega sklada, ki teče v dogodkovni zanki `hio`:

- IPv4 in IPv6 odkrivata vzporedno; ko enojni sklad ni na voljo, se medsebojno ne blokirata;
- Varovalni tekmovalnik, ki temelji na EWMA RTT in eksponentnem ohlajanju, glasuje po skupinah ponudnikov (`ConsensusTally`);
- Integrira `PlatformNetMonitor` (Linux `AF_NETLINK`, macOS `PF_ROUTE` in večplatformsko vračanje na izpraševanje); po spremembi omrežnega vmesnika ali usmerjanja se osvežitev sproži po oknu za odpravo tresenja.

### `DhtProber` in hladni zagon zrcal

Prek [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) se najprej poizvedujejo AAAA zapisi BitTorrentovih korenskih vozlišč pri DoH, kot sta Alibaba in Tencent, nato pa se pošljejo zahtevki BEP 32 / BEP 42 z `"want": ["n4", "n6"]`. Po potrebi se pridobijo uradne `.torrent` datoteke Ubuntu z zrcal TUNA univerze Tsinghua in USTC ter prek IPv6 Trackerja in BT sporočil `PORT` hladno zažene lokalno omrežje DHT z nizko zakasnitvijo.

### Branje posnetkov in kopiranje med jedri

`current` omogoča nitno lokalno branje najnovejšega posnetka brez alokacije.

`replica_channel()` ustvari kanal SPSC; `add_replica_tx(tx)` pripne pošiljateljski konec k storitvi in takoj potisne kopijo trenutnega posnetka. `spawn_replica_listener(rx)` v delovnem jedru zažene poslušalec replike; javne končne točke je mogoče deliti brez vzajemnih zaklepov ali atomskih spremenljivk.

`trigger_refresh()` zahteva, da ozadje takoj izvede eno odkrivanje.

## Funkcijske zastavice

Težke odvisnosti privzeto niso omogočene, zato `bbb` in jedrni `msync` ohranjata majhen obseg brez TLS:

- `doh`: razčlenjevanje DoH po RFC 8484, ki uvede [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) in TLS/zahtevkovni sklad `hio`;
- `dht`: kodiranje in dekodiranje BitTorrent Mainline DHT; skupaj z `doh` omogoča odkrivanje prek omrežja;
- `mirror`: hladni zagon zrcal IPv6 DHT, implicitno vključuje `doh` in `dht`;
- `netmon`: izvorno poslušanje omrežnih dogodkov prek Linux `AF_NETLINK` / macOS `PF_ROUTE`; če ni omogočeno, se vrne na izpraševanje;
- `full`: vse zgoraj našteto.

STUN refleksija, pregled lokalnih omrežnih vmesnikov, glasovanje s soglasjem in konfiguracijske vrste so vedno na voljo.
