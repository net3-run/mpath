# Plurfonta DoH rekura rezolvo

`mpath-doh` bazas sur la unu-kurula finacia asinkrona rulumtempo [hio](https://atomgit.com/net3/hio) por implementi RFC 8484 DoH rezolvilon. Ĉe starto ĝi entenas bootstrap IP-adresojn de enlandaj (Ali, Tencent, 360) kaj internaciaj (Cloudflare, Google, Quad9) ĉifraj nodoj; sen plenskripta DNS eblas fari paralelan konkurecan rezolvon.

Internage per adapta kontraŭpesa planado, TTL-limitita kaso kaj venenfiltrado oni certigas haveblecon kaj malgrandan latencan; la tuta ĉeno ne uzas `Arc`, verŝlovojn aŭ atomajn operaciojn.

## Uzado kaj interfaco

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Konstruu plurfontan konkurecan rezolvilon; integritaj statikaj IP de enlandaj kaj internaciaj DoH-nodoj
    let resolver = DohResolver::new(DohCfg::default());
    // Paralele rezolu AAAA- kaj A-registrojn, aŭtomate filtrante venenon aŭ nepublikajn adresojn
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Konstrukto de la rezolvil

`DohResolver::new` kreas fadenlokan rezolvilon laŭ `DohCfg`. Ĉiu superrita nodo havas propran bootstrap IP-blankliston; defaŭlte enlandaj nodoj estas prioritaj kaj disdividiĝas laŭ pluraj operantaj grupoj.

### Rezolvaj metodoj

`resolve_a`, `resolve_aaaa`, `resolve_txt` kaj `resolve_dual` ĉiuj konkuras per paralela kontraŭpesa maniero. Ĉe `NxDomain` oni konservas la semantikon de aŭtoritata negativa respondo; `resolve_dual` sendas samtempe AAAA- kaj A-entojn por malpligrandigi la latencan de la unua pakaĵa konekto en duŝtaka scenaro.

### Respondfiltrado

`is_sane_dns_ip` kontrolos, ĉu la responda adreso apartenas al tutmonde direkteblaj publikaj intervaloj, kaj interceptas privatajn retajn segmentojn, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo, kaj kutimajn DNS-venenajn nigrtruajn IP-adresojn.
