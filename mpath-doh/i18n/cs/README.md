# Vícezdrojový rekurzivní překlad přes DoH

`mpath-doh` implementuje překladač DoH podle RFC 8484 na jednojádrovém asynchronním runtime [hio](https://atomgit.com/net3/hio) založeném na dokončování operací. Při spuštění obsahuje vestavěné bootstrapové IP adresy šifrovaných uzlů v Číně (Alibaba, Tencent, 360) i mezinárodních uzlů (Cloudflare, Google, Quad9), takže umožňuje souběžný překlad s výběrem nejrychlejší odpovědi bez použití nešifrovaného DNS.

Interně zajišťuje dostupnost a nízkou latenci pomocí adaptivního plánování redundantních dotazů, mezipaměti omezené hodnotami TTL a filtrování otrávených odpovědí. V celém řetězci zpracování se nepoužívá `Arc`, zámky ani atomické operace.

## Použití a rozhraní

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Vytvoření vícezdrojového překladače s výběrem nejrychlejší odpovědi a vestavěnými statickými IP adresami čínských a mezinárodních uzlů DoH
    let resolver = DohResolver::new(DohCfg::default());
    // Souběžně překládá záznamy AAAA a A a automaticky filtruje otrávené nebo neveřejné adresy
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Vytvoření překladače

`DohResolver::new` vytvoří podle `DohCfg` překladač lokální pro vlákno. Ke každému upstreamu je přiřazen samostatný seznam povolených bootstrapových IP adres. Ve výchozím nastavení mají přednost uzly v Číně a po seskupení podle různých operátorů se promíchají.

### Metody překladu

Metody `resolve_a`, `resolve_aaaa`, `resolve_txt` a `resolve_dual` souběžně závodí pomocí redundantních dotazů. Při výskytu `NxDomain` zachovávají sémantiku autoritativní negativní odpovědi. `resolve_dual` současně odesílá dotazy AAAA a A, čímž zkracuje latenci navázání spojení prvním paketem v prostředí duálního stacku.

### Filtrování odpovědí

`is_sane_dns_ip` ověřuje, zda adresa v odpovědi patří do globálně směrovatelného veřejného rozsahu, a blokuje privátní rozsahy, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo a běžné blackhole IP adresy používané při otravě DNS.
