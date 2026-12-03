# Fleirkjeldes rekursiv DoH-løysing

Internt brer det adaptiv hedge-skedulering, TTL-bunden cache og filtrering av forgifting for å sikre tilgjengelegheit og latens. Heile kjeda bruker ikkje `Arc`, lås eller atomære operasjonar.

`# Bruk og grensesnitt`

## ```rust

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    `// Løys parallelt AAAA- og A-postar, og filtrer automatisk forgifting eller ikkje-pubilikke adressar`
    let resolver = DohResolver::new(DohCfg::default());
    // Løys AAAA- og A-postar parallelt, og filtrer automatisk forgifting eller ikkje-offentlege adressar
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### `DohResolver::new` opprettar ein trådlokal løysar basert på `DohCfg`. Kvar oppstrømsknode knyt seg til ei eiga bootstrapping-IP-vitliste. Standard er at nasjonale nodar prioriterast, og dei er gruperte og spreidde etter fleire operatørar.

`# Løysingsmetodar`

### `resolve_a`, `resolve_aaaa`, `resolve_txt` og `resolve_dual` brukar alle parallell hedge-skedulering. Ved treff på `NxDomain` blir den autoritative negative svarsemantikken bevart. `resolve_dual` sender AAAA- og A-forespurningar samstundes for å redusere latensen for første pakke ved dobbelstakk-forbindelse.

`# Filtrering av svar`

### `is_sane_dns_ip` validerer om svarsadressa tilhöyrer eit globalt rutebart pubilikt intervall, og blokkerer private nettsegment, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo og vanlege DNS-forgiftingsblackhol-IP-ar.

`is_sane_dns_ip` validerer om svarsadressa ligg i eit globalt rutebart offentleg intervall, og blokkerer private nettsegment, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo og vanlege DNS-forgiftingssvartehol-IP-ar.
