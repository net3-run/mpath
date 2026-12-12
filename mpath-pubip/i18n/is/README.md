# Tvístaða uppgötvun almennra netfanga og nettopólegs

`mpath-pubip` veitir ósamhliða tvístaða uppgötvun almennra IPv4 / IPv6-fanga fyrir fjölleiðar NAT-gjör, flokkun STUN-hegðunar frá mörgum uppsprettum, kalda ræslu BitTorrent IPv6 Mainline DHT og pallavíxlandi hlustun á endurtengingu eftir tengingarbrot.

Það aðskilur almennt netfang eðlisfræðilegs netviðmóts, sýndarfang yfirlagsnetsins og einkafang staðarnetsins: uppgötvun almenns nets er lögð til atkvæðagreiðslu samkvæmt meirihluta veitenda frá ólíkum ASN til að koma í veg fyrir að einn hnútur falsi niðurstöður; yfirlagið greinir sjálfkrafa Tailscale / WireGuard / ZeroTier og útilokar `docker`, `clash` og `198.18.0.0/15`.

## Notkun og viðmót

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Ræstu bakgrunnsþjónu fyrir uppgötvun almennra netfanga og hlustun á netbreytingum í kerfinu
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Bíddu þar til fyrsta tvístaða STUN- og BT-DHT-uppgötvun nær meirihlutasamþykki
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

Tvístaða uppgötvunar- og lífhaldsþjónur sem keyra í `hio`-atburðarhringnum:

- IPv4 og IPv6 uppgötva samhliða; þegar einn staðli er óaðgengilegur hindrar hann ekki hinn;
- Andstæð kapphlaup byggt á EWMA RTT og veldislegri kælingu, með atkvæðagreiðslu samkvæmt veitendahópum (`ConsensusTally`);
- Samþætt `PlatformNetMonitor` (Linux `AF_NETLINK`, macOS `PF_ROUTE` og pallavíxlandi endurkall); þegar netviðmót eða beining breytist virkjast endurnýjun eftir tafaþröskuld.

### `DhtProber` og kalda ræsla spegla

Fyrst er farið yfir [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) til að leita AAAA-færslu BitTorrent-rótahnúta hjá Alibaba, Tencent og öðrum með DoH, og síðan sent BEP 32 / BEP 42-fyrirspurnir með `"want": ["n4", "n6"]`. Þegar þörf krefur er hlaðið niður opinberum Ubuntu-`.torrent`-skráum frá speglum TUNA við Tsinghua-háskóla og University of Science and Technology of China, og staðbundin DHT-netkerfi með lágri seinkingu eru keldhleypað með IPv6 Tracker og BT `PORT`-skilaboðum.

### Aðgangur að skjámyndum og afritun milli kjarna

`current` veitir þráðbundinn aðgang að nýjustu skjámyndinni án minnisúthlutunar.

`replica_channel()` býr til SPSC-rás; `add_replica_tx(tx)` tengir sendandann við þjóninn og sendir þegar í stað eina eintak af núverandi skjámynd. `spawn_replica_listener(rx)` ræður speglhlustun á verkakjarna og gerir kleift að deila almennum netenda án samræmisloka eða atómstaka.

`trigger_refresh()` biður bakgrunninn um að hefja uppgötvun samstundis.

## Eiginleikahleðslur

Þungar háðanir eru ekki virkjaðar sjálfgefið; þess vegna halda `bbb` og kjarninn `msync` litlum stærðum án TLS:

- `doh`: RFC 8484 DoH-þýðing, sem innleiðir [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) og TLS/fyrirspurnarstakann í `hio`;
- `dht`: kóðun og afkóðun BitTorrent Mainline DHT, sem ásamt `doh` gerir kleift að uppgötva netkerfi á netinu;
- `mirror`: kalda ræsla spegla fyrir IPv6 DHT, sem felur í sér `doh` og `dht`;
- `netmon`: innbyggð hlustun á netatburði með Linux `AF_NETLINK` / macOS `PF_ROUTE`; ef hún er ekki virkjuð er endurkall notað;
- `full`: allir eiginleikarnir hér að ofan.

STUN-endurkast, skönnun staðbundinna netkorta, meirihlutasamþykki og stillingargerðir eru alltaf tiltæk.
