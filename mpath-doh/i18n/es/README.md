# Resolución recursiva DoH multifuente

`mpath-doh` implementa un resolvedor DoH conforme a RFC 8484 sobre [hio](https://atomgit.com/net3/hio), un runtime asíncrono de un solo núcleo basado en finalización. Desde el arranque incorpora las IP de bootstrap de nodos cifrados nacionales (Alibaba, Tencent y 360) e internacionales (Cloudflare, Google y Quad9), lo que permite resolver mediante carreras concurrentes sin recurrir a DNS en texto claro.

Internamente, la planificación adaptativa con cobertura, la caché acotada por TTL y el filtrado de envenenamiento garantizan la disponibilidad y la latencia; toda la cadena prescinde de `Arc`, bloqueos y operaciones atómicas.

## Uso e interfaces

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Construye un resolvedor de carreras multifuente, con IP estáticas integradas de nodos DoH nacionales e internacionales
    let resolver = DohResolver::new(DohCfg::default());
    // Resuelve registros AAAA y A simultáneamente y filtra automáticamente las direcciones envenenadas o no públicas
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Creación del resolvedor

`DohResolver::new` crea un resolvedor local al hilo a partir de `DohCfg`. Cada upstream se vincula a una lista blanca independiente de IP de bootstrap; de forma predeterminada, se da prioridad a los nodos nacionales y se mezclan por grupos de distintos operadores.

### Métodos de resolución

`resolve_a`, `resolve_aaaa`, `resolve_txt` y `resolve_dual` compiten mediante cobertura concurrente. Cuando se obtiene `NxDomain`, se conserva la semántica de respuesta negativa autoritativa; `resolve_dual` lanza simultáneamente consultas AAAA y A, lo que reduce la latencia del primer paquete al establecer conexiones de doble pila.

### Filtrado de respuestas

`is_sane_dns_ip` comprueba si la dirección de la respuesta pertenece a un intervalo público enrutable a nivel mundial y bloquea redes privadas, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo y las IP de agujero negro habituales asociadas al envenenamiento de DNS.
