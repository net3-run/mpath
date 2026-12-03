# Multi-källig DoH-rekursiv upplösning

`mpath-doh` är en RFC 8484 DoH-upplösare implementerad på [hio](https://atomgit.com/net3/hio), en enkärnig kompletteringsbaserad asynkron körtid. Vid start ingår inbyggda bootstrap-IP:er för krypterade noder i Kina (Alibaba, Tencent, 360) samt internationella noder (Cloudflare, Google, Quad9), vilket möjliggör parallell konkurrensupplösning utan okrypterad DNS.

Intern säkerställer adaptiv hedge-schemaläggning, TTL-begränsad cache och DNS-förgiftningfiltrering tillgängligheten och latensen; hela kedjan är fri från `Arc`, lås och atomära operationer.

## Användning och gränssnitt

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Bygger en multi-källig race-upplösare med inbyggda statiska IP:er för kinesiska och internationella DoH-noder
    let resolver = DohResolver::new(DohCfg::default());
    // Parallell upplösning av AAAA- och A-poster med automatiskt filtrering av förgiftade eller icke-offentliga adresser
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Konstruera upplösaren

`DohResolver::new` skapar en trådlokal upplösare utifrån `DohCfg`. Varje upstream är kopplad till en oberoende vitlista av bootstrap-IP:er, där kinesiska noder har förväntning som standard och är fördelade per operatörsgrupp.

### Upplösningsmetoder

`resolve_a`, `resolve_aaaa`, `resolve_txt` och `resolve_dual` utför alla konkurrensupplösning via parallell hedge. Vid träff på `NxDomain` bevaras den auktoritativa negativa svarsemantiken; `resolve_dual` skickar AAAA- och A-förfrågningar samtidigt för att minska latensen vid dubbelstacks första pakets anslutning.

### Svarfiltrering

`is_sane_dns_ip` validerar att svarsadresser tillhör globalt routningsbara offentliga intervall och blockerar privata nätsegment, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo samt vanliga IP:er som DNS-förgiftningssvarta hål.
