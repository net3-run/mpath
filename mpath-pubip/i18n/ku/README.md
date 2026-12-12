# Dîtina Adresa Dina ya Dual-Stack û Topolojiya Torê

`mpath-pubip` ji bo derbasbûna NAT ya pir-raloyî, dîtina asînkron a adresa dual-stack a torê ya dina ya IPv4 / IPv6, kategorîzasyona STUN ya pir-chavkanî, sar-destpêka DHT ya Mainline IPv6 ya BitTorrent û lêgerîna veguherandina platformên cuda pêk tîne.

Ew adresa xetên din ên fîzîkî, adresa vîrtûel a over-net û adresa xweser a LAN cuda dike: dîtina xetên din bi vîsaya lihevkirinê ya rêje-jihezkirinê ji hêlê çalavberên ASN cuda pêk tê, ji derbûna nodekê xelas dike; over-net Tailscale / WireGuard / ZeroTier bi xweber nas dike û `docker`, `clash` û `198.18.0.0/15` derdixe derve.

## Bikaranîn û Rûpêş

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Xizmeta lêşenga guherînên torê ya sîstem û adresa torê ya dina di paşperînê de dest pê dike
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Li benda ku dîtina STUN ya dual-stack û DHT ya BT carina yekem bigihîje lihevkirina rêje-jihezkirinê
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

Xizmeta dîtina dual-stack û zindî-vedarkirinê ya li ser xulasa bûyeran a `hio`:

- IPv4 û IPv6 her yek bi paralel dîtina xwe pêk tînin, dema dual-destek nekar be, yekê din rê nade;
- Rêxistina şerîbûnê bi serbestî-vedarkirinê ya ser EWMA RTT û sarbûna eksponansiyel, vîsa bi koma çalavberan (`ConsensusTally`);
- Hevkirîna `PlatformNetMonitor` (Linux `AF_NETLINK`, macOS `PF_ROUTE` û vegera polîngkirinê ya pir-platform), piştî guherîna xeta torê an rê di pencereya anti-jêrkirinê de nûbûnê dikişîne.

### `DhtProber` û Sar-Destpêka Nûkar

Bi [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) serîlêdana AAAA ya kokên BitTorrent ên DoH yên Alî, Tencent hwd. bi serwerî dipirsin, û daxwazên BEP 32 / BEP 42 bi `"want": ["n4", "n6"]` dişînin. Dema hewce be, `.torrent` yên fermî yên Ubuntu ji nûkaran ên Tsinghua TUNA û USSTC didînin, û tora DHT ya herêmî ya dereng-kêmkirinê bi IPv6 Tracker û nîşana BT `PORT` sar-destpêk dikin.

### Xwendina Nûkar û Kopîkirina Di Navbera Nukleusan de

`current` xwendina nûkara dawî ya ser-xetayî û bê-allokasyonê peyda dike.

`replica_channel()` kanala SPSC çêdike; `add_replica_tx(tx)` aliyê şandeyê veqetîne ser xizmet û zû nûkara niha dişîne. `spawn_replica_listener(rx)` lêşengê nûkarê li ser nuklusa xebatkarê dest pê dike, bêyî serbixwebûna ji kilîlên mutex an guherbarên atomî xetên dînê parve dike.

`trigger_refresh()` daxwaza dîtinek zû di paşperînê de çêdike.

## Vexwînên Taybetmendiyê

Bi awayê bingehîn caran giran têne çalak kirin, ji ber vê yekê `bbb` û tena `msync` bê mezina TLS dimînin:

- `doh`: Çareserkirina DoH ya RFC 8484, bînvakirina [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) û stoka TLS/daxwaza `hio`;
- `dht`: Kodkirin/kodekirina DHT ya Mainline ya BitTorrent, bi `doh` re dîtina çalakkirinê;
- `mirror`: Sar-destpêka nûkara DHT ya IPv6, bi awayê nepişandî `doh` û `dht` dihîst;
- `netmon`: Lêşenga bûyerên torê yên xweyî Linux `AF_NETLINK` / macOS `PF_ROUTE`, dema neçalak be biceribîne polîngkirin;
- `full`: Hemû yên jor.

Vegerandina STUN, skirîna rêya torê ya herêmî, vîsa lihevkirinê û cureyên sêwirandinê her dem tên bikaranîn.
