# Fuasgladh ath-chuairteach DoH ioma-shruthach

Tha `mpath-doh` stèidhichte air [hio](https://atomgit.com/net3/hio), rèith-ama asynchroneach crìochnaichte aon-chern, gus parser DoH RFC 8484 a chruthachadh. Aig an toiseach, tha IPannan bootstrap air an cur a-steach airson nodan crioptaichte taigh-dhachaigh (Alibaba, Tencent, 360) agus eadar-nàiseanta (Cloudflare, Google, Quad9), gun DNS soilleir airson farpais cho-fhillte.

Taobh a-staigh, tha sgiobadh frith-risg fhaicealta, stòr crìochnaichte TTL, agus sgrìonadh poisons a' dèanamh cinnteach ri-làthachd is dàil; air an t-slighe iomlan, chan eil `Arc`, lùban no obraichean atomach air an cleachdadh.

## Cleachdadh agus eadar-aghaidh

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Cruthaich parser ioma-shruthach farpais, le IPannan stèidhichte airson nodan DoH taigh-dhachaigh agus eadar-nàiseanta
    let resolver = DohResolver::new(DohCfg::default());
    // Fuasglaich AAAA agus A gu co-fhillte, agus sgrìon poisons no seòladaich neo-phoblach gu fèin-ghluasadach
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Cruthachadh an parser

Cruthaicheas `DohResolver::new` parser eagra-lìn ionadail stèidhichte air `DohCfg`. Tha gach stòr-uisge a' ceangal liosta geal IPannan bootstrap neo-eisimeileach, le buaidh taigh-dhachaigh an toiseach, air a sgaoileadh a rèir buidhnean ioma-ochraichean.

### Modhan fuasglaidh

Tha `resolve_a`, `resolve_aaaa`, `resolve_txt` is `resolve_dual` uile a' cur iomairtean a-mach gu parallel le sgiobadh frith-risg. Nuair a bhrùthas `NxDomain`, thathar a' cumail semantic freagairt ùghdarrasach àicheil; tha `resolve_dual` a' cur a-mach AAAA agus A aig an aon àm, a' lughdachadh dàil chiad-phacaid eadar dhà-staiceadh.

### Sgrìonadh freagairtean

Dèanar `is_sane_dns_ip` dearbhadh a bheil seòladh fhreagairt ann an raon poblach eadar-nàiseanta ri-tharraing, a' sgrìonadh raonan prìobhaideach, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo, agus IPannan poisons DNS cumanta a tha mar bhàbhdh-mullach.
