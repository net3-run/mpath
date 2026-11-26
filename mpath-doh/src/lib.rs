//! `qio`-based multi-source RFC 8484 DNS-over-HTTPS (DoH) resolver.
//!
//! Designed for zero-chicken-and-egg NAT/DHT bootstrapping with built-in China
//! domestic (`dns.alidns.com`, `doh.pub`, `doh.360.cn`) and global anycast
//! (`cloudflare-dns.com`, `dns.google`, `dns.quad9.net`) bootstrap IPs,
//! latency-ranked hedged racing, DNS poisoning filtering, and TTL caching.

mod bootstrap;
mod client;
mod error;
mod filter;
mod wire;

pub use bootstrap::{DEFAULT_PROVIDER_LI, DohProviderSpec, DohScheme};
pub use client::{DohCfg, DohProvider, DohResolver, ProviderStat, default_resolver};
pub use error::{DohError, Result};
pub use filter::{filter_addr_li, is_sane_dns_ip};
pub use wire::{DohQType, DohReply, decode_dns_reply, encode_dns_query};
