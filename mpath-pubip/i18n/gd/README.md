# Lorg seòlaidhean pùblike dual-staick is topaloigheas lìonra

Bheir `mpath-pubip` lorgaichean asioncronach dual-staick seòlaidhean pùblike IPv4 / IPv6, roinneadh earrach ioma-thùs STUN, fionnsgalach fuar DHT Prìomh-thrachas BitTorrent IPv6 is làimhseachadh ath-cheangail eadar-phlataform do dh'fhithidhean NAT ioma-slighe.

Sgaraidh e seòlaidhean pùblike slatan fiosaigeach, seòlaidhean bhìrteüeil lìonra eagar is seòlaidhean prìobhaidh LAN: lorg seòlaidhean pùblike le bhòt consensus quorum bho sholaraichean ASN eadar-dhealaichte, gus boghaireachd aon nòid a sheachnadh; feuch an tèid Tailscale / WireGuard / ZeroTier a aithneachadh gu fèin-ghluaiseach agus `docker`, `clash` is `198.18.0.0/15` a dhìonadh.

## Cleachdadh is Eadar-aghaidh

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Tòisich seirbheis-luchd-fasg seòlaidhean pùblike is atharrachaidhean lìonra an t-siostam sa chùl
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Feasg a' chiad lorg dual-staick STUN is BT DHT quorum consensus a ruighinn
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

Seirbheis lorg dual-staick is cumail-beò a tha a' ruith san aiseal-tachartasan `hio`:

- Bidh IPv4 is IPv6 a' lorg gu co-àireamhach, gun bhad air a chur air aon stàca nuair nach eil an tè eile ri fhaighinn;
- Racaeadair sgapadh stèidhichte air EWMA RTT is fuarachadh eileagach, votadh a-rèir an t-solaraiche (`ConsensusTally`);
- Tha `PlatformNetMonitor` (Linux `AF_NETLINK`, macOS `PF_ROUTE` is tuairneag-polladh eadar-phlataform) air a chur a-steach, agus bidh ùrachadh air a thòiseachadh an dèidh uinneag dhè-dhobhaidh nuair a bhios slat no slighe ag atharrachadh.

### `DhtProber` is fionnsgalach fuar meirg

Tro [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh), lorg teisteanasan AAAA nòid-rathaid BitTorrent DoH (Alibaba, Tencent, msaa.) a' toirt ùine; cuir foillseachadh BEP 32 / BEP 42 le `"want": ["n4", "n6"]`. Ma tha feum air, thig `.torrent` oifigeil Ubuntu bho mheirgean Tsinghua TUNA is USTC, agus fionnsgalach fuar lìonra DHT dàil-ìosal dhomhainn tro Thracker IPv6 is teachdaireachd `PORT` BT.

### Leughadh sgeul is còpachadh eadar-chroise

Bheir `current` leughadh sgeul as ùire, sònraichte don teineil, gun roinn.

Cruthaich `replica_channel()` slat SPSC; ceanglaich `add_replica_tx(tx)` an seòrsaiche ris an t-seirbheis agus brùth sgeul chùrra a-nis. Tòisich `spawn_replica_listener(rx)` sealladair meirg air croise an obair, a' roinn ceàrnagan pùblike gun muiliche no caochladair atomic.

Faigh `trigger_refresh()` lorg a dhèanamh sa chùl sa bhad.

## Sgòthan feartan

Chan eil eisimeileachdan trom air an cur an gnìomh gu sìor-thrèighear, agus mar sin tha `bbb` is `msync` còrach gan cumail gun mheudachadh TLS:

- `doh`: mìneachadh DoH RFC 8484, a' toirt a-steach [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) is steack TLS/foillseachaidh `hio`;
- `dht`: criochnachadh is dhìothachadh DHT Prìomh-thrachas BitTorrent, le `doh` faodar lorg sa bhad;
- `mirror`: fionnsgalach fuar meirg DHT IPv6, a' ciallachadh `doh` is `dht`;
- `netmon`: làimhseachadh tachartasan lìonra fùisneach Linux `AF_NETLINK` / macOS `PF_ROUTE`, tuairneag-polladh ma chan eil air a chur an gnìomh;
- `full`: gach nì gu h-àrd.

Tha siongheal STUN, sganadh adapteran lìonra ionadail, votadh consensus agus seòrsaí stèidheachaidh an-còrr ri fhaighinn.
