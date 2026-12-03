# Večvirnska rekurzivna DoH rešitev

`mpath-doh` implementira reševalnik DoH po RFC 8484 na osnovi edrojedrno zaključnega asinhrono tekočega okolja [hio](https://atomgit.com/net3/hio). Ob zagonu so vgrajeni zagonski IP naslovi šifriranih vozlišč domačih (Ali, Tencent, 360) in mednarodnih (Cloudflare, Google, Quad9), kar omogoča hkratno tekmujoče reševanje brez potrebe po razkritem DNS.

Za zagotovitev razpoložljivosti in zakasnitve interni uporablja prilagodljivo pokritno razporejanje, predpomnilnik z omejitvijo TLL in filtriranje DNS strupenja. Celotna pot ne uporablja `Arc`, ključav ali atomskih operacij.

## Uporaba in vmesnik

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Ustvari večvirnski tekmujoči reševalnik z vgrajenimi statičnimi IP naslovi domačih in mednarodnih DoH vozlišč
    let resolver = DohResolver::new(DohCfg::default());
    // Hkrati rešuje zapise AAAA in A ter samodejno filtrira strupene ali nejavne naslove
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Ustvarjanje reševalnika

`DohResolver::new` ustvari navlčno lokalni reševalnik na podlagi `DohCfg`. Vsak zgornji tok je povezan z neodvisnim belim seznamom zagonskih IP naslovov; privzeto imajo prednost domača vozlišča, razdeljena po skupinah več operaterjev.

### Metode reševanja

`resolve_a`, `resolve_aaaa`, `resolve_txt` in `resolve_dual` vse uporabljajo hkratno pokritno tekmovanje. Ob zadetku `NxDomain` se ohrani pomen avtoritativnega negativnega odgovora; `resolve_dual` hkrati odda zaporazila AAAA in A, kar zmanjša zakasnitev vzpostavitve prve povezave v dvojnem prostoru.

### Filtriranje odgovorov

`is_sane_dns_ip` preveri, ali naslov odgovora spada v svetovno usmerljiv javni interval, ter blokira privatne mrežne razrede, CGNAT (`100.64.0.0/10`), lažne IP naslove, Teredo ter pogoste DNS strupne IP naslove črnih luknj.
