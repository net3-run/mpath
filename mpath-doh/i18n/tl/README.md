# Recursive na Resolution ng Multi-Source na DoH

Ang `mpath-doh` ay nagpapatupad ng isang RFC 8484 DoH resolver batay sa [hio](https://atomgit.com/net3/hio), isang single-core, completion-based na asynchronous runtime. Sa pag-startup, built-in na ang mga bootstrap IP ng mga encrypted node sa China (Alibaba, Tencent, 360) at ng mga internasyonal na node (Cloudflare, Google, Quad9), kaya makakapag-concurrent racing resolution ito nang hindi nangangailangan ng plaintext DNS.

Sa loob, ginagamit nito ang adaptive hedged scheduling, TTL-bounded na cache, at poisoning filtering upang matiyak ang availability at mababang latency, at walang ginagamit na `Arc`, lock, o atomic operation sa buong chain.

## Paggamit at Mga Interface

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Bumuo ng multi-source racing resolver na may built-in na mga static IP ng mga lokal at internasyonal na DoH node
    let resolver = DohResolver::new(DohCfg::default());
    // Sabay-sabay na i-resolve ang mga AAAA at A record, at awtomatikong i-filter ang mga poisoned o non-public address
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Pagbuo ng Resolver

Gumagawa ang `DohResolver::new` ng thread-local na resolver batay sa `DohCfg`. Bawat upstream ay nakatali sa sarili nitong whitelist ng bootstrap IP; bilang default, inuuna ang mga node sa China, at pinangangkat at inihahalo ang mga ito ayon sa iba't ibang carrier.

### Mga Paraan ng Pag-resolve

Ang `resolve_a`, `resolve_aaaa`, `resolve_txt`, at `resolve_dual` ay lahat ay nagre-race gamit ang concurrent hedging. Kapag `NxDomain` ang resulta, pinapanatili ang semantics ng authoritative negative response; sabay na ipinapadala ng `resolve_dual` ang mga AAAA at A query, kaya nababawasan ang first-packet latency sa pag-establish ng dual-stack na koneksyon.

### Pag-filter ng Response

Sinusuri ng `is_sane_dns_ip` kung nasa globally routable na pampublikong range ang address sa response, at hinaharang nito ang mga private network range, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo, at mga karaniwang blackhole IP sa DNS poisoning.
