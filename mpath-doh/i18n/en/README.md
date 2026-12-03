# Multi-Source DoH Recursive Resolution

`mpath-doh` implements an RFC 8484 DoH resolver on the [hio](https://atomgit.com/net3/hio) single-core, completion-based async runtime. It ships with bootstrap IPs for encrypted resolvers in China (Alibaba, Tencent, 360) and abroad (Cloudflare, Google, Quad9), enabling concurrent racing resolution without plaintext DNS.

Internally, adaptive hedged scheduling, a TTL-bounded cache, and poisoning filters ensure availability and low latency, with no `Arc`, locks, or atomic operations anywhere in the pipeline.

## Usage and API

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Create a multi-source racing resolver with built-in static IPs for DoH servers in China and abroad
    let resolver = DohResolver::new(DohCfg::default());
    // Resolve AAAA and A records concurrently, automatically filtering out poisoned responses and non-public addresses
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Creating a Resolver

`DohResolver::new` creates a thread-local resolver from a `DohCfg`. Each upstream is bound to its own bootstrap IP allowlist. Chinese nodes are preferred by default, with nodes grouped and shuffled across multiple ISPs.

### Resolution Methods

`resolve_a`, `resolve_aaaa`, `resolve_txt`, and `resolve_dual` all use concurrent hedged racing. When `NxDomain` is returned, authoritative negative-response semantics are preserved; `resolve_dual` issues AAAA and A queries simultaneously, reducing first-packet connection setup latency in dual-stack scenarios.

### Response Filtering

`is_sane_dns_ip` checks whether response addresses fall within globally routable public IP ranges, blocking private ranges, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo, and common DNS poisoning blackhole IPs.
