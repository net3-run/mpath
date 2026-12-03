# Resolució recursiva DoH multisorig

`mpath-doh` implementa un analitzador DoH de l'RFC 8484 sobre el temps d'execució asíncron complet de nucli únic de [hio](https://atomgit.com/net3/hio). L'arrencada incorpora els IP de bootstrap integrats dels nodes xifrats domèstics (Ali, Tencent, 360) i internacionals (Cloudflare, Google, Quad9), de manera que es pot resoldre de forma concurrent per competició sense necessitat de DNS en text pla.

Internament empra una programació adaptativa de cobertura, una memòria cau amb límit de TTL i un filtratge de contaminació per garantir la disponibilitat i la latència, i no fa servir `Arc`, bloquejos ni operacions atòmiques en tot el circuit.

## Ús i interfície

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Construeix un analitzador de competició multisorig, amb els IP estàtics dels nodes DoH domèstics i internacionals integrats
    let resolver = DohResolver::new(DohCfg::default());
    // Resol de forma concurrent els registres AAAA i A, i filtra automàticament adreces contaminades o no públiques
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Construcció de l'analitzador

`DohResolver::new` crea un analitzador local de filera a partir de `DohCfg`. Cada amunt s'associa a una llista blanca d'IP de bootstrap independent, amb prioritat pels nodes domèstics per defecte, i es distribueix agrupat per operadors múltiples.

### Mètodes de resolució

`resolve_a`, `resolve_aaaa`, `resolve_txt` i `resolve_dual` competeixen tots per mètode adaptatiu de cobertura. En detectar `NxDomain` es preserva la semàntica de la resposta negativa d'autoritat; `resolve_dual` emet simultàniament consultes AAAA i A, reduint la latència del primer paquet en connexions dual-stack.

### Filtratge de respostes

`is_sane_dns_ip` valida que les adreces de resposta pertanyin a intervals de xarxa pública enrutables a nivell global, i intercepciona segments privats, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo i adreces IP de forat negre habituals de contaminació DNS.
