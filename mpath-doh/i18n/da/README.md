# Rekursiv opløsning med DoH fra flere kilder

`mpath-doh` implementerer en DoH-resolver efter RFC 8484 baseret på [hio](https://atomgit.com/net3/hio), en enkeltkernet, completion-baseret asynkron runtime. Den har fra opstart indbyggede bootstrap-IP'er til krypterede noder i Kina (Alibaba, Tencent, 360) og internationalt (Cloudflare, Google, Quad9), så der kan udføres parallelle, konkurrerende opslag uden DNS i klartekst.

Internt sikrer adaptiv hedging-planlægning, TTL-begrænset caching og filtrering af DNS-forgiftning tilgængelighed og lav latenstid, og der anvendes hverken `Arc`, låse eller atomare operationer i hele processen.

## Anvendelse og grænseflader

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Opret en resolver, hvor flere kilder konkurrerer, med indbyggede statiske IP'er til kinesiske og internationale DoH-noder
    let resolver = DohResolver::new(DohCfg::default());
    // Opløs AAAA- og A-poster samtidigt, og filtrer automatisk DNS-forgiftning og ikke-offentlige adresser fra
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Oprettelse af en resolver

`DohResolver::new` opretter en trådlokal resolver ud fra `DohCfg`. Hver upstream er knyttet til sin egen hvidliste over bootstrap-IP'er. Som standard prioriteres kinesiske noder, og de grupperes og blandes på tværs af flere operatører.

### Opløsningsmetoder

`resolve_a`, `resolve_aaaa`, `resolve_txt` og `resolve_dual` udfører alle konkurrerende opslag med samtidig hedging. Ved `NxDomain` bevares semantikken i det autoritative negative svar. `resolve_dual` sender AAAA- og A-forespørgsler samtidigt, hvilket reducerer tiden til den første pakke ved etablering af dual-stack-forbindelser.

### Filtrering af svar

`is_sane_dns_ip` kontrollerer, om adressen i svaret tilhører et globalt rutebart, offentligt adresseområde, og blokerer private netværkssegmenter, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo samt almindelige blackhole-IP'er ved DNS-forgiftning.
