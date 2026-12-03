use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use hio::dns::AddrList;
use mpath_link::{is_public_ipv4, is_public_ipv6};

/// Returns `true` when `ip` is globally routable and does not match known
/// domestic ISP DNS poisoning / sinkhole destinations observed on `A`/`AAAA`.
#[must_use]
pub fn is_sane_dns_ip(host: &str, ip: IpAddr) -> bool {
  match ip {
    IpAddr::V4(v4) => is_sane_v4(host, v4),
    IpAddr::V6(v6) => is_sane_v6(host, v6),
  }
}

fn is_sane_v4(host: &str, ip: Ipv4Addr) -> bool {
  let [a, b, c, _] = ip.octets();
  // Reject Meta/Facebook `31.13.64.0/18` commonly injected by domestic DNS poisoning
  // when resolving non-Meta hosts (e.g. `dht.libtorrent.org`).
  if a == 31 && b == 13 && (64..=127).contains(&c) && !is_meta_host(host) {
    return false;
  }
  is_public_ipv4(ip)
}

fn is_sane_v6(host: &str, ip: Ipv6Addr) -> bool {
  let seg = ip.segments();
  // Reject Meta/Facebook `2a03:2880::/32` (`face:b00c`) sinkhole poisoning
  // when resolving unrelated infrastructure hosts such as BitTorrent DHT roots.
  if seg[0] == 0x2a03 && seg[1] == 0x2880 && !is_meta_host(host) {
    return false;
  }
  is_public_ipv6(ip)
}

const META_DOMAIN_LI: &[&str] = &[
  "facebook.com",
  "fbcdn.net",
  "whatsapp.com",
  "instagram.com",
  "meta.com",
];

fn is_meta_host(host: &str) -> bool {
  let h = host.trim_end_matches('.');
  META_DOMAIN_LI
    .iter()
    .any(|suffix| h.eq_ignore_ascii_case(suffix) || ends_with_dot_domain(h, suffix))
}

fn ends_with_dot_domain(host: &str, domain: &str) -> bool {
  let Some(prefix_len) = host.len().checked_sub(domain.len() + 1) else {
    return false;
  };
  let raw = host.as_bytes();
  raw.get(prefix_len) == Some(&b'.')
    && raw
      .get(prefix_len + 1..)
      .is_some_and(|tail| tail.eq_ignore_ascii_case(domain.as_bytes()))
}

/// Filters a decoded address list in-place, removing poisoned or private IPs.
pub fn filter_addr_li(host: &str, mut raw_li: AddrList) -> AddrList {
  raw_li.retain(|ip| is_sane_dns_ip(host, *ip));
  raw_li
}
