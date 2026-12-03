# Monilähteinen DoH-rekursiivinen resoluutio

`mpath-doh` perustuu [hion](https://atomgit.com/net3/hio) yksiydiseen, ei-ohjaavaan (non-blocking) async-runtimeen ja toteuttaa RFC 8484 -määrittelyn mukaisen DoH-resolverin. Käynnistyksessä on esiasetettu kotimaisten (Ali, Tencent, 360) ja kansainvälisten (Cloudflare, Google, Quad9) kryptointisolmujen ohjaus-IP-osoitteet, jolloin rinnakkaisaa kilpailevaa resoluutiota voidaan tehdä ilman avointa DNS:ää.

Sisäisesti adaptiivinen hedging-skaulaus, TTL-rajattu välimuisti ja myrkytyssuodatus takaavat käytettävyyden ja viiveen. Koko putkessa ei käytetä `Arc`:ia, lukkoja eikä atomiopeeraatioita.

## Käyttö ja rajapinta

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Luo monilähteinen kilpaileva resolveri; kotimaisten ja kansainvälisten DoH-solmujen staattiset IP-osoitteet on esiasetetut
    let resolver = DohResolver::new(DohCfg::default());
    // Resoloi AAAA- ja A-tietueita rinnakkaistina ja suodata automaattisesti myrkytetty tai ei-julkinen osoite
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Resolvelan luonti

`DohResolver::new` luo thread-lokaalin resolverin `DohCfg`-määritelmän perusteella. Jokainen ylävirta on sidottu omaan ohjaus-IP-valkolistoonsa. Oletuksena kotimaiset solmut ovat ensisijaisia, ja ne on jaoteltu monien operaattoreiden joukkoon.

### Resoluutiotavat

`resolve_a`, `resolve_aaaa`, `resolve_txt` ja `resolve_dual` kaikki kilpailevat rinnakkaista hedging-menetelmää käyttäen. `NxDomain`-osumassa säilytetään valtaava kielteinen vastaussemantiikka. `resolve_dual` lähettää AAAA- ja A-kyselyt samanaikaisesti, mikä pienentää kaksipinoisen (dual-stack) ensimmäisen paketin yhdistämisviivettä.

### Vastauksien suodatus

`is_sane_dns_ip` validoi, että vastausosoitteet kuuluvat globaalisti reitittävien julkinen IP-alueiden piiriin, ja estää yksityiset verkkoalueet, CGNATin (`100.64.0.0/10`), Fake-IP:n, Teredon sekä yleiset DNS-myrkytyksen mustat reiät (IP-osoitteet).
