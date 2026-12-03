# Multi-bron DoH rekursiewe resolusie

`mpath-doh` is gebaseer op die enkel-kern, voltooi-gesentreerde asinronse runtime [hio](https://atomgit.com/net3/hio) en implementeer 'n RFC 8484 DoH-resolwer. Dit beskik by opstart oor ingeboude bootstrap-IP's vir inlig (Alibaba, Tencent, 360) en internasionale (Cloudflare, Google, Quad9) versleutelde knoppunte, wat konkurrente wedloop-resolusie sonder helder-tekst-DNS moontlik maak.

Intern word aanpassende heding-skedulering, TTL-beperkte kas en vergif-filtering gebruik om beskikbaarheid en vertraging te waarborg; die volledige spoor gebruik nie `Arc`, sluite of atoombewerkinge nie.

## Gebruik en koppelvlakke

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Konstrueer die multi-bron wedloop-resolwer, met ingeboude statiese IP's vir inlig- en internasionale DoH-knoppunte
    let resolver = DohResolver::new(DohCfg::default());
    // Konkurrente resolusie van AAAA- en A-rekords, met outomatiese filtering van vergif- of nie-openbare-netwerkadresse nie
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Resolwer konstrueer

`DohResolver::new` skep 'n draadplaaslike resolwer gebaseer op `DohCfg`. Elke stroomop is aan 'n onafhanklike bootstrap-IP-witslys gebind, met inlig-knoppunte as voorkeur, en versprei in groepe oor verskeie maaksels.

### Resolusiemetodes

`resolve_a`, `resolve_aaaa`, `resolve_txt` en `resolve_dual` wed alkonkurrente met heding. By 'n `NxDomain`-treffer word outoritêre ontkennende-antwoord-semantiek behou; `resolve_dual` stuur AAAA- en A-navrae gelyktydig om die dubbelstapel eerste-pakket-koppelvertraging te verlaag.

### Antwoordfiltering

`is_sane_dns_ip` verifieer of die antwoordadresse tot wêreldwyd roteerbare openbare-netwerkintervalle behoort, en onderskep privaat-netwerksegmente, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo en algemene DNS-vergif swartgat-IP's.
