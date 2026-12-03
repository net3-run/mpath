# Çareserkirina rekursîf a DoH ji gelek çavkaniyan

`mpath-doh` li ser runtime-a asînkron a li ser bingeha temamî ya tek-kirinî ya [hio](https://atomgit.com/net3/hio) çareserkerê DoH yê RFC 8484 çêdike. Dema destpêketinê IP-yên rehêkî yên nodeyên xetûnkirinî yên navxweyî (Alibaba, Tencent, 360) û navneteweyî (Cloudflare, Google, Quad9) di nav de ne; bêyî DNS-a ne-xetûnkirî bi hevgirtî çareserkirina lezgîn pêk tîne.

Di nav de rêxistina hedc-ê adaptîf, cache-a bi sînorê TTL û filîtirina zehmerînê ji bo peyamebûn û dîretiyê temîdin dikin; li ser hemû zincîr `Arc`, kilîsk an operasyonên atomî nayên bikaranîn.

## Bikaranîn û Rêxistin

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Çareserkerê lezgînî yê gelek çavkaniyan çêdike; IP-yên statîk yên nodeyên DoH yê navxweyî û navneteweyî di nav de ne
    let resolver = DohResolver::new(DohCfg::default());
    // Bi hevgirtî kayîtên AAAA û A çareser dike û otomatîk adreseşên zehmerîn an ne-aweneke navxweyî filîltrî dike
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Çêkirina çareserkerê

`DohResolver::new` li gorî `DohCfg` çareserkerê her-helû-he çêdike. Her jorê ve girêdayî rêzeya spî ya IP-yên rehêkî ye; bi jorî nodeyên navxweyî li serê ne, û li gorî gelek operatîran dabeş dikin.

### Metoda çareserkirinê

`resolve_a`, `resolve_aaaa`, `resolve_txt` û `resolve_dual` bi awayê hevgirtî-hedc lezgîn dikin. Dema `NxDomain` tê xeta, wateya bersiva negatîf a jorî diparêsin; `resolve_dual` di heman demê de pirsên AAAA û A dişîne, dîretîna sazişta destpêkê bi destpêkirina du-stek kêm dike.

### Filîtirina bersivan

`is_sane_dns_ip` kontrol dike ka adresa bersivê di navbêrên aweneke navxweyî yên global de ye an na, û segmantên navxweyî, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo û IP-yên qeraxa zehmerînê yên DNS yên gelemperî asteng dike.
