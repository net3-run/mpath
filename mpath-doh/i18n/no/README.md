# Multi-kilde DoH rekursiv oppløsning

`mpath-doh` implementerer en RFC 8484 DoH-oppløser basert på [hio](https://atomgit.com/net3/hio), en enkjerners fullføringsbasert asynkrone runtime. Ved oppstart er bootstrap-IP-adresser for både nasjonale (Ali, Tencent, 360) og internasjonale (Cloudflare, Google, Quad9) krypterte noder innebygd, slik at parallell konkurransebasert oppløsning kan utføres uten ren tekst DNS.

Internt benyttes adaptiv hedge-basert planlegging, TTL-begrenset caching og giftfiltrering for å ivareta tilgjengelighet og latens. Hele kjeden bruker ikke `Arc`, lås eller atomære operasjoner.

## Bruk og grensesnitt

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Oppretter en multi-kilde konkurransebasert resolver med innebygde statiske IP-adresser for nasjonale og internasjonale DoH-noder
    let resolver = DohResolver::new(DohCfg::default());
    // Parallell oppløsning av AAAA- og A-poster, med automatisk filtrering av giftige eller ikke-offentlige adresser
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Opprette resolver

`DohResolver::new` oppretter en trådlokal resolver basert på `DohCfg`. Hver oppstrømskilde er bundet til en egen bootstrap-IP-hviteliste. Som standard har nasjonale noder prioritet, og de grupperes og spres over flere operatører.

### Oppløsningsmetoder

`resolve_a`, `resolve_aaaa`, `resolve_txt` og `resolve_dual` bruker alle parallell hedge-basert konkurranse. Ved `NxDomain`-treff bevares den autoritative negative svarsemantikk; `resolve_dual` sender både AAAA- og A-forespørsler samtidig for å redusere latensen på første pakke i dual-stack-oppkobling.

### Svarfiltrering

`is_sane_dns_ip` validerer at svaradresser faller innenfor globalt rutbare offentlige intervaller, og blokkerer private nettverk, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo og vanlige DNS-giftige svart hull IP-adresser.
