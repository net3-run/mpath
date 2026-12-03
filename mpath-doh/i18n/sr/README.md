# Višesrodno rekurzivno rešavanje DoH-a

`mpath-doh` je RFC 8484 DoH rešer implementiran na asinhronom runtime-u sa završnim modelom na jednom jezgru [hio](https://atomgit.com/net3/hio). Pri pokretanju ugrađene su bootstrap IP adrese domaćih (Ali, Tencent, 360) i međunarodnih (Cloudflare, Google, Quad9) šifrovanih čvorova, čime se omogućava konkurentno rešavanje bez plain-text DNS-a.

Interno se koriste adaptivno hedge raspoređivanje, TTL-ograničena keš memorija i filter otrova radi obezbeđenja dostupnosti i latencije, a u celom lancu ne koriste se `Arc`, zaključavanja ni atomske operacije.

## Upotreba i interfejs

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Konstrukcija višesrodnog konkurentnog rešera, ugrađene statičke IP adrese domaćih i međunarodnih DoH čvorova
    let resolver = DohResolver::new(DohCfg::default());
    // Konkurentno rešavanje AAAA i A zapisa uz automatsko filtriranje otrovnih ili privatnih adresa
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Konstrukcija rešera

`DohResolver::new` kreira thread-lokalni rešer na osnovu `DohCfg`. Svaki upstream ima nezavisnu bootstrap IP belu listu; domaći čvorovi imaju prioritet po podrazumevanju, a raspoređeni su u grupama po više operatera.

### Metode rešavanja

`resolve_a`, `resolve_aaaa`, `resolve_txt` i `resolve_dual` koriste konkurentno hedge raspoređivanje. Kod `NxDomain` rezultata očuvana je semantika autoritativnog negativnog odgovora; `resolve_dual` istovremeno šalje AAAA i A upite, smanjujući latenciju prvog paketa pri uspostavljanju veze u dual-stack okruženju.

### Filtriranje odgovora

`is_sane_dns_ip` proverava da li se adresa odgovora nalazi u globalno rutabilnom javnom opsegu, blokira privatne segmente, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo i uobičajene IP crne rupe za DNS otrov.
