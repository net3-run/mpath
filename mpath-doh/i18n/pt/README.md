# Resolução recursiva de DoH com múltiplas fontes

O `mpath-doh` implementa um resolvedor DoH RFC 8484 sobre o [hio](https://atomgit.com/net3/hio), um runtime assíncrono mononúcleo baseado em conclusão. Na inicialização, já traz incorporados os IPs de bootstrap de nós criptografados chineses (Alibaba, Tencent, 360) e internacionais (Cloudflare, Google, Quad9), permitindo resoluções concorrentes em disputa sem DNS em texto simples.

Internamente, o escalonamento adaptativo com hedging, o cache limitado por TTL e a filtragem de envenenamento garantem disponibilidade e baixa latência, sem utilizar `Arc`, bloqueios nem operações atômicas em toda a cadeia.

## Utilização e interfaces

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Cria um resolvedor multifonte com disputa, com IPs estáticos incorporados de nós DoH chineses e internacionais
    let resolver = DohResolver::new(DohCfg::default());
    // Resolve registros AAAA e A de forma concorrente e filtra automaticamente endereços envenenados ou não públicos
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Construção do resolvedor

O `DohResolver::new` cria um resolvedor local à thread com base em `DohCfg`. Cada upstream tem a sua própria lista de IPs de bootstrap permitidos; por padrão, os nós chineses têm prioridade e são intercalados em grupos de várias operadoras.

### Métodos de resolução

`resolve_a`, `resolve_aaaa`, `resolve_txt` e `resolve_dual` realizam disputas com hedging concorrente. Quando o resultado é `NxDomain`, preservam a semântica da resposta negativa autoritativa; `resolve_dual` envia simultaneamente consultas AAAA e A, reduzindo a latência do primeiro pacote no estabelecimento de conexões dual-stack.

### Filtragem de respostas

`is_sane_dns_ip` verifica se o endereço da resposta pertence a um intervalo público globalmente roteável, bloqueando redes privadas, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo e IPs de blackhole comuns em envenenamentos de DNS.
