# Risoluzione ricorsiva DoH multi-sorgente

`mpath-doh` si basa sul runtime asincrono single-core di tipo completion-based [hio](https://atomgit.com/net3/hio) per implementare un resolver DoH RFC 8484. All'avvio include IP bootstrap preconfigurati per nodi crittografici nazionali (Ali, Tencent, 360) e internazionali (Cloudflare, Google, Quad9), consentendo la risoluzione racing concorrente senza DNS in chiaro.

Internamente impiega scheduling di hedging adattivo, cache con TTL limitato e filtraggio anti-poisoning per garantire disponibilità e latenza; l'intera pipeline non utilizza `Arc`, lock né operazioni atomiche.

## Utilizzo e interfaccia

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Costruisce il resolver multi-sorgente con racing, con IP statici preconfigurati per i nodi DoH nazionali e internazionali
    let resolver = DohResolver::new(DohCfg::default());
    // Risolve in modo concorrente i record AAAA e A, filtrando automaticamente gli indirizzi avvelenati o non pubblici
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Costruzione del resolver

`DohResolver::new` crea un resolver thread-local a partire da `DohCfg`. Ogni upstream è associato a una whitelist di IP bootstrap indipendente; di default i nodi nazionali hanno la precedenza, distribuiti per gruppo di operatore.

### Metodi di risoluzione

`resolve_a`, `resolve_aaaa`, `resolve_txt` e `resolve_dual` adottano tutti il meccanismo di racing con hedging concorrente. In caso di `NxDomain` viene preservata la semantica della risposta negativa autoritativa; `resolve_dual` emette contemporaneamente query AAAA e A, riducendo la latenza del primo pacchetto nella connessione dual-stack.

### Filtraggio delle risposte

`is_sane_dns_ip` verifica che gli indirici di risposta appartengano a intervalli pubblici globalmente instradabili, bloccando subnet private, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo e i comuni IP blackhole da poisoning DNS.
