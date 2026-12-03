# Többforrású DoH rekurzív feloldás

A `mpath-doh` a [hio](https://atomgit.com/net3/hio) egy magos, completion-alapú aszinkron futásidőn alapozva valósítja meg az RFC 8484 DoH feloldót. Indításkor beépített hazai (Alibaba, Tencent, 360) és nemzetközi (Cloudflare, Google, Quad9) titkosított csomópontok bootstrap IP-címei állnak rendelkezésre, így szöveges DNS nélkül is párhuzamos versenyeztetéssel oldja meg a névfeloldást.

Belsőleg adaptív hedge-ütemezéssel, TTL-korlátos gyorsítótárral és DNS-mérgezés szűréssel biztosítja az elérhetőséget és a késleltetést; a teljes láncban nem használ `Arc`-ot, zárat vagy atomi műveleteket.

## Használat és interfész

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Többforrású versenyeztetéses feloldó létrehozása, beépített hazai és nemzetközi DoH csomópontok statikus IP-címeivel
    let resolver = DohResolver::new(DohCfg::default());
    // Párhuzamos AAAA és A rekord feloldás, valamint mérgezéses vagy nem nyilvános címek automatikus kiszűrése
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Feloldó konstrukciója

A `DohResolver::new` a `DohCfg` alapján szál-lokális feloldót hoz létre. Minden upstreamhez független bootstrap IP-fehérlista kötődik, alapértelmezetten a hazai csomópontok élveznek prioritást, és a kéréseket több szolgáltatócsoport között szétosztják.

### Feloldási metódusok

A `resolve_a`, `resolve_aaaa`, `resolve_txt` és `resolve_dual` mind párhuzamos hedge-módban versenyezteti a kéréseket. `NxDomain` találat esetén az autoritatív negatív válasz jelentését megőrzi; a `resolve_dual` egyszerre indít AAAA és A lekérdezést, csökkentve a dual-stack első csomag kapcsolódási késleltetését.

### Válaszszűrés

Az `is_sane_dns_ip` ellenőrzi, hogy a válaszban szereplő IP-cím globálisan routolható nyilvános intervallumba tartozik-e, és kiszűri a privát hálószegmenseket, a CGNAT-ot (`100.64.0.0/10`), a Fake-IP-t, a Teredo-t, valamint a gyakori DNS-mérgezési fekete lyuk IP-címeket.
