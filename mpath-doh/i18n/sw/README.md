# Uchambuzi wa Urejea wa DoH wa Chanzo Nyingi

`mpath-doh` inajengwa kwenye [hio](https://atomgit.com/net3/hio) runtime asynchronic ya kiini kimoja ili kutekeleza mchambuzi wa RFC 8484 DoH. Kuanzia, inajengwa na IP za kuanzisha za nodi za usimulizi za ndani ya nchi (Ali, Tencent, 360) na za kimataifa (Cloudflare, Google, Quad9), na kuridhisha uchambuzi wa ushindani kwa pamoja bila DNS ya mwongozo wazi.

Ndani, inatumia usanduzaji wa mabibi wa kufanana, hifadhi yenye kikomo cha TTL, na kuchuja sumu ili kudhibitisha matumizi na mchezo, wakati njia yote haitumii `Arc`, vidhibiti, au vitendo vya atomiki.

## Matumizi na Kijenzi

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Kuunda mchambuzi wa ushindani wa chanzo nyingi, wenye IP za imara za nodi za DoH za ndani ya nchi na za kimataifa
    let resolver = DohResolver::new(DohCfg::default());
    // Uchambuzi kwa pamoja wa rekodi za AAAA na A, na kuchuja kiotomatiki sumu au anwani zisiyo za umma
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Kuunda Mchambuzi

`DohResolver::new` inaunda mchambuzi wa mnyororo mmoja kulingana na `DohCfg`. Kila mrundikizi unaorodheshwa anahusishwa na orodha ya IP za kuanzisha ya pekee, na kwa chaguo msingi nodi za ndani ya nchi zinapandishwa, na kusamba kwa makundi ya wabuni wengine.

### Mbinu za Uchambuzi

`resolve_a`, `resolve_aaaa`, `resolve_txt` na `resolve_dual` zote hufanya ushindani kwa usanduzaji wa mabibi kwa pamoja. Wakati `NxDomain` inapatikana, maana ya jibu la kukataa la rasmi hufikiriwa; `resolve_dual` hutoa swali za AAAA na A kwa pamoja, na kupunguza mchezo wa kurudisha pakiti ya kwanza ya ujenzi wa kiungo cha pacha.

### Kuchuja Majibu

`is_sane_dns_ip` huthibitisha kama anwani ya jibu inatoka kwenye eneo la umma la nchi nzima, na kudhibiti sehemu za mtandao binafsi, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo, na IP za sumu za kawaida za DNS.
