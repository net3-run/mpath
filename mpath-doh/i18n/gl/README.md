# Resolución recursiva DoH multi-fonte

`mpath-doh` implementa un resolutor DoH da RFC 8484 sobre o tempo de execución asíncrono de núcleo único e baseado en completamento de [hio](https://atomgit.com/net3/hio). Na iniciación, incorpórase unha lista integrada de IPs de arranque para nós cifrados de China (Ali, Tencent, 360) e internacionais (Cloudflare, Google, Quad9), o que permite unha resolución competitiva en paralelo sen necesidade de DNS en texto plano.

Internamente, emprégase unha planificación adaptativa de cobertura, unha caché con límite de TTL e un filtrado contra envenenamento para garantir a dispoñabilidade e a latencia; en toda a cadea non se usan `Arc`, bloqueos nin operacións atómicas.

## Uso e interface

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Constrúe un resolutor competitivo multi-fonte, con IPs estáticas integradas para nós DoH de China e internacionais
    let resolver = DohResolver::new(DohCfg::default());
    // Resolve en paralelo rexistros AAAA e A, e filtra automaticamente envenenamento ou enderezos non públicos
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Construción do resolutor

`DohResolver::new` crea un resolutor local de fío a partir de `DohCfg`. Cada fonte ten unha lista branca de IPs de arranque independente; por defecto, os nós de China teñen prioridade e repártense en grupos por varios operadores.

### Métodos de resolución

`resolve_a`, `resolve_aaaa`, `resolve_txt` e `resolve_dual` compiten todos mediante unha estratexia de cobertura en paralelo. Cando se obtén un `NxDomain`, consérvase a semántica da negación autoritativa; `resolve_dual` emite simultaneamente consultas AAAA e A, reducindo a latencia de establecemento do primeiro paquete en entornos de dúas pilas.

### Filtrado de respostas

`is_sane_dns_ip` valida se os enderezos da resposta pertencen ao intervalo de enderezos públicos globalmente roteables, bloqueando subredes privadas, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo e os IPs de pozo común de envenenamento DNS.
