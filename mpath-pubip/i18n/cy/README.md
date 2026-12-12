# Profi cyfeiriadau cyhoeddus dwy-stack a thopoleg rhwydwaith

Mae `mpath-pubip` yn darparu profi asyncron cyfeiriadau cyhoeddus dwy-stack IPv4 / IPv6 ar gyfer treiddio NAT aml-lwybr, dosbarthu ymddygiad STUN aml-fynhonnell, cychwyn oer BitTorrent IPv6 Mainline DHT, a gwrando ailgysylltu ar ôl torri cysylltiad ar draws platfformau.

Mae'n gwahanu cyfeiriadau cyhoeddus portiau rhwydwaith ffisegol, cyfeiriadau rhithwir rhwydwaith goruchod a chyfeiriadau preifat rhwydwaith lleol: caiff darganfod cyhoeddus ei bleidleisio gan gydsyniad quorum darparwyr o sawl ASN gwahanol, gan atal un nodi o darparu gwybodaeth ffug; mae rhwydwaith goruchod yn adnabod Tailscale / WireGuard / ZeroTier yn awtomatig, ac yn eithrio `docker`, `clash` a `198.18.0.0/15`.

## Defnydd a rhyngwynebau

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Dechrau gwasanaeth gwrando ar gyfeiriadau cyhoeddus a newidiadau rhwydwaith system yn y cefndir
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Arhosi hyd nes i'r profiad STUN dwy-stack a BT DHT cyntaf gyrraedd cydsyniad quorum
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

Gwasanaeth profi dwy-stack a chadw byw sy'n rhedeg yn nhrwydded digwyddiadau `hio`:

- Mae IPv4 ac IPv6 yn cael eu profi'n gyfochrog ar wahân; pan nad yw un stack ar gael, nid ydynt yn rhwystro ei gilydd;
- Cystadleuydd gwrthbwyso sylfaenol ar EWMA RTT ac oeri esbonyddol, sy'n bleidio yn grwpiau darparwyr (`ConsensusTally`);
- Integreiddio `PlatformNetMonitor` (Linux `AF_NETLINK`, macOS `PF_ROUTE` a throediad ar draws platfformau fel ymyloniad), ac ar ôl newid port rhwydwaith neu lwybr, mae ffenestr atal osgiliad yn cau ac yn achosi diweddariad.

### `DhtProber` a chychwyn oer drychoedd

Drwy [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh), mae'n ymholi cofnodion AAAA nodau gwreiddiol BitTorrent ar DoH Alibaba, Tencent ac eraill yn flaenllaw, ac yn anfon gofynion BEP 32 / BEP 42 gyda `"want": ["n4", "n6"]`. Pan fo angen, mae'n tynnu ffeiliau `.torrent` swyddogol Ubuntu o drychoedd TUNA Tsinghua a Phrifysgol Gwyddoniaeth a Thechnoleg Tsieina, ac yn cychwyn oer rhwydwaith DHT lleol â latrwm isel drwy IPv6 Tracker a phacynnau `PORT` BT.

### Darllen sglodion a chopa rhwng cnewyllynau

Mae `current` yn darparu darllen sglodyn diweddaraf sy'n lleol i drwad ac yn dim gynnydd.

Mae `replica_channel()` yn creu sianel SPSC; mae `add_replica_tx(tx)` yn cysylltu'r anfonwr â'r gwasanaeth ac yn gwrthod sglodyn cyfredol ar unwaith. Mae `spawn_replica_listener(rx)` yn dechrau gwrando drych ar gnewyllyn gweithiwr, gan rannu pwynt terfynol cyhoeddus heb ddibynnu ar gloch gollwng na newidyn atomig.

Mae `trigger_refresh()` yn gofyn i'r cefndir ddechrau profi ar unwaith.

## Swits nodweddion

Nid yw dibyniaethau trwm yn cael eu galluogi'n ddiofyn, felly mae `bbb` a'r craidd `msync` yn cadw'n ddim â phwyllgronniant TLS:

- `doh`: dadansoddiad DoH RFC 8484, sy'n cyflwyno [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) a stack TLS/gofyniadau `hio`;
- `dht`: codio a dadgodio BitTorrent Mainline DHT, sy'n galluogi profi ar-lein gyda `doh`;
- `mirror`: cychwyn oer drych IPv6 DHT, sy'n cynnwys `doh` a `dht` yn ymddangosiadol;
- `netmon`: gwrando digwyddiadau rhwydwaith brodorol `AF_NETLINK` / `PF_ROUTE` ar Linux / macOS, ac yn troi'n ôl i droedi pan nad yw'n cael ei alluogi;
- `full`: pob un o'r uchod.

Mae adlewyrchiad STUN, sganio cardiau rhwydwaith lleol, pleidleisio cydsyniad a mathau cyfluniad bob amser ar gael.
