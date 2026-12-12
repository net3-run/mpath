# Seoladh poiblí dhá stac agus braite topolaíochta líonra

Is é `mpath-pubip` an soláthraí do bhriseadh trí NAT ilbhealach; soláthraíonn sé braite asionchrónaigh dhá stac ar shuíomhanna poiblí IPv4 / IPv6, aicmiú iompraíochta STUN ilfhoinseach, tosú fuar BitTorrent IPv6 Mainline DHT, agus éisteacht athnasctha as líne ilardánach.

Seoirtí sé suíomhanna poiblí na gcomhéadan líonra fisiciúil, suíomhanna fíorúla an líonra chumhdaigh agus suíomhanna príobháideacha an líonra áitiúil: déantar suíomhanna poiblí a aimsiú trí vótáil chomhthoil ar líonra comhlántach ó sholáthraithe a bhfuil ASNanna éagsúla acu, ag seachaint bréagairt aon nód aonair; aithníonn an líonra chumhdaigh Tailscale / WireGuard / ZeroTier go huathoibríoch agus fágtar `docker`, `clash` agus `198.18.0.0/15` ar lár.

## Úsáid agus comhéadain

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Seirbhís éisteachta cúlra a thosú chun suíomhanna poiblí agus athruithe líonra an chórais a bhreathnú
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Fan go sroichtear comhthoil líonra comhlántach don chéad bhrath STUN dá stac agus BT DHT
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

Seirbhís braite agus coinníolachais dhá stac a rithíonn i lúb imeachta `hio`:

- Déanann IPv4 agus IPv6 braite comhuaineach go neamhspleácha; nuair nach bhfuil stac amháin ar fáil, ní chuireann sé bac ar an stac eile;
- Gléas rásaíochta frithchuingeach bunaithe ar EWMA RTT agus fuarú easpónantúil, a vótálann de réir ghrúpaí soláthraithe (`ConsensusTally`);
- Comhtháthaítear `PlatformNetMonitor` (`AF_NETLINK` ar Linux, `PF_ROUTE` ar macOS agus cúltaca polltha ilardánach); nuair a athraíonn comhéadan líonra nó bealach, spreagtar nuashonrú tar éis fhuinneog chosc-chorraí.

### `DhtProber` agus tosú fuar mírora

Trí [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh), cuardaítear ar dtús taifid AAAA na ngráinní BitTorrent ag DoH Alibaba, Tencent agus soláthraithe eile, agus seoltar iarratais BEP 32 / BEP 42 ina bhfuil `"want": ["n4", "n6"]`. Má bhíonn sé riachtanach, íoslódáiltear `.torrent` oifigiúil Ubuntu ó mhiroir TUNA Tsinghua agus Ollscoil STC, agus úsáidtear Tracker IPv6 agus teachtaireachtaí `PORT` BT chun líonra DHT áitiúil íseallanúin a thosú go fuar.

### Léamh taifid agus cóipeáil idir chroíthe

Soláthraíonn `current` léamh taifid is déanaí atá áitiúil don snáithín agus nach n-úsáideann aon leithdháileadh.

Cruthaíonn `replica_channel()` cainéal SPSC; ceanglaíonn `add_replica_tx(tx)` an seoltaí leis an tseirbhís agus sheolann sé cóip láithreach den taifead reatha. Tosaíonn `spawn_replica_listener(rx)` éisteachtóir mírora ar chroí oibrithe, ag ligean críochphointí poiblí a roinnt gan ghá le glacadh comhroinnte ná athrúil adamhacha.

Iarraíonn `trigger_refresh()` ar an gcúlra braite a thionscnamh láithreach.

## Scaoileanna gnéithe

De réir réamhshocraithe, ní ghníomhachtaítear spleáchais thromchúiseacha, rud a choinníonn `bbb` agus an croí `msync` gan TLS agus le méid beag:

- `doh`: Réiteach RFC 8484 DoH, ag cur staca TLS/íocthí [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) agus `hio` isteach;
- `dht`: Codáil agus déchodáil BitTorrent Mainline DHT, in comhpháirt le `doh` chun iniúchadh ar líne a dhéanamh;
- `mirror`: Tosú fuar macasamhaithe IPv6 DHT, lena n-áirítear `doh` agus `dht` go hintuigthe;
- `netmon`: Breathnú bunaidh ar imeachtaí líonra Linux `AF_NETLINK` / macOS `PF_ROUTE`, agus nuair nach bhfuil sé gníomhachtaithe, luaidh ar pholladh;
- `full`: Gach rud thuas.

Tá athchaitheamh STUN, scanadh cártaí líonra áitiúla, vótáil chomhchuí agus cineálacha socrúcháin ar fáil i gcónaí.
