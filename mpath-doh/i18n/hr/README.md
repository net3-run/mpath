# Višesorsna DoH rekurzivna rezolucija

`mpath-doh` na temelju [hio](https://atomgit.com/net3/hio) jednokernog asinkronog runtime-a s dovršenjem implementira RFC 8484 DoH rezolver. Pri pokretanju ugrađeni su bootstrap IP-ovi domaćih (Alibaba, Tencent, 360) i međunarodnih (Cloudflare, Google, Quad9) enkripcijskih čvorova, pa je moguće konkurentno nadmetanje pri rezolviranju bez plain-text DNS-a.

Interno se koristi adaptivno hedge raspoređivanje, TTL-ograničeni keš i filtriranje trovanja DNS-om kako bi se osigurala dostupnost i latencija; kroz cijeli lanak ne koriste se `Arc`, zaključci niti atomske operacije.

## Upotreba i sučelje

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Konstruirajte višesorsni konkurentni rezolver s ugrađenim statičkim IP-ovima domaćih i međunarodnih DoH čvorova
    let resolver = DohResolver::new(DohCfg::default());
    // Konkurentno rezolviranje AAAA i A zapisa uz automatsko filtriranje trovanja ili adresa izvan javnog raspona
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Konstrukcija rezolvera

`DohResolver::new` prema `DohCfg` stvara thread-lokalni rezolver. Svaki upstream je vezan uz neovisnu bijelu listu bootstrap IP-ova; zadano se daju prednost domaćim čvorovima, a raspoređeni su po grupama više ISP-ova.

### Metode rezolviranja

`resolve_a`, `resolve_aaaa`, `resolve_txt` i `resolve_dual` svi koriste konkurentno hedge nadmetanje. Pri pogovoru na `NxDomain` čuva se semantika autoritativnog negativnog odgovora; `resolve_dual` istovremeno šalje AAAA i A upite, čime smanjuje latenciju prvog paketa pri uspostavi dvostacke veze.

### Filtriranje odgovora

`is_sane_dns_ip` provjerava pripada li adresa odgovora globalno rutabilnom javnom rasponu; presreće privatne segmente, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo te uobičajene IP-ove crne rupe DNS trovanja.
