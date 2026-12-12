# Du-staka publika adreso kaj topologia detektado de reto

`mpath-pubip` provizas asinkronan du-stakan publikan detektadon de IPv4 / IPv6 por multvoja NAT-travido, klasifikadon de plurfonta STUN-agado, malvarman startigon de BitTorrent IPv6 Mainline DHT kaj transplatforman aŭskultadon de rekonectiĝo post interrompo.

Ĝi separas la publikan adreson de la fizika retinterfaco, la virtualan adreson de la superreta tavolo kaj la privatan adreson de la loka reto: la publikan rettrovadon voĉdonas provizantoj kun diversaj ASN laŭ kvorumkonsento, por malhelpi unuopajn nodojn falsi rezultojn; la superreta tavolo aŭtomate identigas Tailscale / WireGuard / ZeroTier kaj ekskludas `docker`, `clash` kaj `198.18.0.0/15`.

## Uzo kaj interfaco

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Startigu fonan servon por aŭskulti publikajn adresojn kaj ŝanĝojn en la sistema reto
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Atendu, ĝis la unua du-staka STUN kaj BT DHT detektado atingos kvorumkonsenton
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

Du-staka detektada kaj vivtena servo funkcianta en la event-ciklo de `hio`:

- IPv4 kaj IPv6 estas detektataj paralele; se unu stako ne disponeblas, ĝi ne malhelpas la alian;
- Kontraŭkura konkurilo bazita sur EWMA RTT kaj eksponenta malvarmigo voĉdonas laŭ provizantgrupoj (`ConsensusTally`);
- Integras `PlatformNetMonitor` (Linux `AF_NETLINK`, macOS `PF_ROUTE` kaj transplatforma reveno al sondado); post ŝanĝo de retinterfaco aŭ rutado, ĝi aktivigas refreŝigon post senbruka periodo.

### `DhtProber` kaj malvarma startigo per speguloj

Per [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh), oni unue serĉas la AAAA-rekordojn de la BitTorrent-radnodoj ĉe DoH-provizantoj kiel Alibaba, Tencent ktp., kaj sendas BEP 32 / BEP 42-rogojn kun `"want": ["n4", "n6"]`. Se necesas, oni elprenas la oficialajn Ubuntu `.torrent`-dosierojn de la speguloj TUNA (Tsinghua) kaj USTC, kaj per IPv6-Trackeroj kaj BT `PORT`-mesaĝoj malvarme startigas la lokan DHT-reton kun malalta latenco.

### Legado de momentbildo kaj transkerna replikado

`current` provizas faden-lokalan, senalokigan legadon de la plejnova momentbildo.

`replica_channel()` kreas SPSC-kanalon; `add_replica_tx(tx)` alhingas la sendanton al la servo kaj tuj puŝas kopion de la nuna momentbildo. `spawn_replica_listener(rx)` en la labor-kerno startigas spegulan aŭskultilon, per kio oni dividas publikajn finpunktojn sen muteco aŭ atomaj variabloj.

`trigger_refresh()` petas, ke la fona sistemo tuj faru unu sondadon.

## Funkciaj ŝaltiloj

Defaŭte pezaj dependaĵoj ne estas aktivigitaj, do `bbb` kaj la kerna `msync` konserviĝas sen TLS-volumeno:

- `doh`: RFC 8484 DoH-parsado, kiu enkondukas [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) kaj la TLS/rogo-stakon de `hio`;
- `dht`: Kodado kaj malkodado de BitTorrent Mainline DHT, kiu kun `doh` ebligas retan sondadon;
- `mirror`: Malvarma startigo de IPv6 DHT-spegulo, kiu implikas `doh` kaj `dht`;
- `netmon`: Nativa aŭskultado de retaj eventoj per Linux `AF_NETLINK` / macOS `PF_ROUTE`; se ne aktivigita, faliĝas al sondado;
- `full`: Ĉiuj supraj.

STUN-reflekto, skanado de lokaj retkartoj, konsensa voĉdonado kaj konfiguraĵaj tipoj ĉiam disponeblas.
