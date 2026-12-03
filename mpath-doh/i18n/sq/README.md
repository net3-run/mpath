# Rezolvim rekursiv DoH me shumë burime

`mpath-doh` implementon rezolverin DoH sipas RFC 8484 bazuar në runtime asinkron me një thel bazuar në përfundime [hio](https://atomgit.com/net3/hio). Në fillim përfshin IP bootstrap të node-ave të koduara të brendshme (Ali, Tencent, 360) dhe ndërkombëtare (Cloudflare, Google, Quad9), duke mundësuar rezolvim konkurent paralel pa DNS me qartësi.

Brenda përdor orcstrim adaptiv me hedhim, kesh me kufi TTL dhe filtrim anti-toksinë për sigurimin e disponueshmërisë dhe vonesës, ndërsa gjithë zinxhi nuk përdor `Arc`, kundra ose operacione atomike.

## Përdorimi dhe interfaqat

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Konstrukt rezolver konkurent me burime të shumëta, me IP statike të node-ave DoH të brendshme dhe ndërkombëtare
    let resolver = DohResolver::new(DohCfg::default());
    // Rezolvim paralel i regjistrimeve AAAA dhe A, me filtrim automatik të toksinës ose adresave jo-publike
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Konstrukt i rezolverit

`DohResolver::new` krijon rezolver të vendosur në sked (thread) bazuar në `DohCfg`. Çdo lart lidhet me listë bardhë të pavarësme IP bootstrap, me prioritet parazgjedhje për node-at e brendshme, të shpërndara sipas grupeve të shumë operatorëve.

### Metodat e rezolvimit

`resolve_a`, `resolve_aaaa`, `resolve_txt` dhe `resolve_dual` gjithë garojnë me mënyrë konkurente me hedhim. Kur goditet `NxDomain`, ruhet semantika e përgjigjes negative autoritare; `resolve_dual` dërgon njëkohësisht pyetjet AAAA dhe A, duke ulur vonesën e pakëtës së parë në ndërtimin e lidhjes dy-stack.

### Filtrimi i përgjigjeve

`is_sane_dns_ip` kontrollon nëse adresa e përgjigjes përket intervalit publik globalisht të rrotullueshëm, duke bllokuar segmentet private, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo dhe IP-ët e njohur të vdekjes së DNS-it si toksina.
