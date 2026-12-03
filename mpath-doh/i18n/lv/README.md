# DoH rekursīvā risināšana no vairākiem avotiem

`mpath-doh` ir balstīts [hio](https://atomgit.com/net3/hio) viena kodola asinhronajā izpildes vidē un implementē RFC 8484 DoH risinātāju. Sāknējot ir iebūvēti lokālie (Ali, Tencent, 360) un starptautiskie (Cloudflare, Google, Quad9) šifrēto mezglu uzskaņu IP adreses, tāpēc bez skaidras formas DNS ir iespējama paralēla sacensību risināšana.

Iekšpusē adaptīvā hedža plānošana, TTL ierobežotais kešs un sabiedzināšanas filtrēšana nodrošina pieejamību un zemu latenci; visā ķēdē netiek izmantoti `Arc`, slēdzenes ne atomārās operācijas.

## Lietošana un saskarne

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Izveido daudzsavienotņu konkurences risinātāju ar iebūvētiem statiskajiem DoH mezglu IP adresēm lokāli un starptautiski
    let resolver = DohResolver::new(DohCfg::default());
    // Paralēli risina AAAA un A ierakstus, automātiski filtrējot apreibinātas vai publiski nepieejamas adreses
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Risinātāja izveide

`DohResolver::new` pēc `DohCfg` izveido vīles lokālo risinātāju. Katrs augšstreama ir saistīts ar neatkarīgu uzskaņu IP baltā saraksta; pēc noklusējuma prioritāti iegūst lokālie mezgli, un sadalījums notiek pa vairāku operatoru grupām.

### Risināšanas metodes

`resolve_a`, `resolve_aaaa`, `resolve_txt` un `resolve_dual` visas veic paralēlu hedža konkurenci. Pie `NxDomain` trāpījuma tiek saglabāta autoritatīvā negatīvās atbildes semantika; `resolve_dual` vienlaikus nosūta AAAA un A vaicājumus, samazinot divu stacku pirmā paketa savienojuma izveides latenci.

### Atbilžu filtrēšana

`is_sane_dns_ip` pārbauda, vai atbildes adrese pieder globāli maršrutējamam publiskajam intervālam, bloķējot privātās tīkla sekcijas, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo un bieži sastopamās DNS apreibināšanas tukšās IP adreses.
