# Rezolvare recursivă DoH din surse multiple

`mpath-doh` este un rezolvator DoH conform RFC 8484, implementat pe baza runtime-ului asincron mononucleu bazat pe finalizări [hio](https://atomgit.com/net3/hio). Încă de la pornire, include adrese IP de bootstrap pentru noduri criptate din China (Alibaba, Tencent, 360) și internaționale (Cloudflare, Google, Quad9), permițând rezolvări concurente în regim de cursă, fără a necesita DNS în text clar.

Intern, planificarea adaptivă cu solicitări suplimentare (hedging), memoria cache limitată prin TTL și filtrarea răspunsurilor otrăvite asigură disponibilitatea și o latență redusă, fără a utiliza `Arc`, blocări sau operații atomice pe întreg parcursul procesării.

## Utilizare și interfețe

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Construiește un rezolvator cu cursă între surse multiple, cu adrese IP statice integrate pentru noduri DoH din China și internaționale
    let resolver = DohResolver::new(DohCfg::default());
    // Rezolvă concurent înregistrările AAAA și A și filtrează automat adresele provenite din otrăvire sau care nu sunt publice
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Construirea rezolvatorului

`DohResolver::new` creează un rezolvator local firului de execuție pe baza `DohCfg`. Fiecare upstream are propria listă albă de adrese IP de bootstrap; în mod implicit, nodurile din China au prioritate și sunt grupate și distribuite pe mai mulți operatori.

### Metode de rezolvare

`resolve_a`, `resolve_aaaa`, `resolve_txt` și `resolve_dual` funcționează toate în regim de cursă, cu hedging concurent. La întâlnirea `NxDomain`, se păstrează semantica răspunsului negativ autoritar; `resolve_dual` trimite simultan interogări AAAA și A, reducând latența stabilirii conexiunii pentru primul pachet în dual-stack.

### Filtrarea răspunsurilor

`is_sane_dns_ip` verifică dacă adresa din răspuns aparține unui interval public rutabil global și blochează rețelele private, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo, precum și adresele IP de tip gaură neagră întâlnite frecvent în otrăvirea DNS.
