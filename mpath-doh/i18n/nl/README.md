# Recursieve DoH-resolutie met meerdere bronnen

`mpath-doh` implementeert een RFC 8484 DoH-resolver op basis van de single-core completion-gebaseerde asynchrone runtime [hio](https://atomgit.com/net3/hio). Bij het opstarten zijn bootstrap-IP's ingebouwd voor binnenlandse (Aliyun, Tencent, 360) en internationale (Cloudflare, Google, Quad9) versleutelde nodes, zodat zonder plaintext-DNS gelijktijdig racend kan worden geresolveerd.

Intern zorgen adaptieve hedge-planning, een cache met begrensde TTL en poisoning-filtering voor beschikbaarheid en latentie; de volledige keten gebruikt geen `Arc`, locks of atomaire bewerkingen.

## Gebruik en interface

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Construeert een multi-source race-resolver met ingebouwde statische IP's van binnenlandse en internationale DoH-nodes
    let resolver = DohResolver::new(DohCfg::default());
    // Resolvet AAAA- en A-records gelijktijdig en filtert automatisch vergiftigde of niet-publieke adressen
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Resolver construeren

`DohResolver::new` maakt op basis van `DohCfg` een thread-local resolver. Elke upstream is gebonden aan een eigen bootstrap-IP-whitelist; standaard hebben binnenlandse nodes voorrang en worden ze verspreid over groepen van meerdere operators.

### Resolve-methoden

`resolve_a`, `resolve_aaaa`, `resolve_txt` en `resolve_dual` racen allemaal met gelijktijdige hedging. Bij een treffer op `NxDomain` blijft de semantiek van een autoritatieve negatieve respons behouden; `resolve_dual` verstuurt tegelijk AAAA- en A-query's, waardoor de latentie van de eerste verbindingsopbouw bij dual-stack afneemt.

### Responsfiltering

`is_sane_dns_ip` controleert of een antwoordadres binnen een wereldwijd routeerbaar openbaar bereik valt, en blokkeert private netwerken, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo en veelvoorkomende DNS-poisoning-blackhole-IP's.
