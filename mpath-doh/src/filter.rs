use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use qio::dns::AddrList;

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
  if ip.is_unspecified()
    || ip.is_loopback()
    || ip.is_link_local()
    || ip.is_multicast()
    || ip.is_broadcast()
    || ip.is_documentation()
  {
    return false;
  }
  // Reject Meta/Facebook `31.13.64.0/18` commonly injected by domestic DNS poisoning
  // when resolving non-Meta hosts (e.g. `dht.libtorrent.org`).
  if a == 31 && b == 13 && (64..=127).contains(&c) && !is_meta_host(host) {
    return false;
  }
  // Reject RFC 1918, CGNAT/Tailscale (100.64/10), Fake-IP (198.18/15), reserved (240/4).
  !(a == 0
    || a == 10
    || (a == 100 && (b & 0xC0) == 0x40)
    || (a == 172 && (b & 0xF0) == 0x10)
    || (a == 192 && b == 0 && c == 0)
    || (a == 192 && b == 168)
    || (a == 198 && (b & 0xFE) == 0x12)
    || a >= 224)
}

fn is_sane_v6(host: &str, ip: Ipv6Addr) -> bool {
  let seg = ip.segments();
  // Only accept 2000::/3 global unicast, excluding non-routable/special sub-ranges.
  if (seg[0] & 0xE000) != 0x2000 {
    return false;
  }
  // Reject Teredo (2001::/32 — commonly returned by GFW DNS poisoning),
  // Orchid/BMWG (2001:2::/48, 2001:10::/28), and docs (2001:db8::/32).
  if seg[0] == 0x2001
    && (seg[1] == 0 || seg[1] == 2 || (seg[1] & 0xFFF0) == 0x0010 || seg[1] == 0x0db8)
  {
    return false;
  }
  // Reject 6to4 (2002::/16).
  if seg[0] == 0x2002 {
    return false;
  }
  // Reject Meta/Facebook `2a03:2880::/32` (`face:b00c`) sinkhole poisoning
  // when resolving unrelated infrastructure hosts such as BitTorrent DHT roots.
  if seg[0] == 0x2a03 && seg[1] == 0x2880 && !is_meta_host(host) {
    return false;
  }
  true
}

fn is_meta_host(host: &str) -> bool {
  let h = host.trim_end_matches('.');
  [
    "facebook.com",
    "fbcdn.net",
    "whatsapp.com",
    "instagram.com",
    "meta.com",
  ]
  .iter()
  .any(|suffix| h.eq_ignore_ascii_case(suffix) || ends_with_dot_domain(h, suffix))
}

fn ends_with_dot_domain(host: &str, domain: &str) -> bool {
  let Some(prefix_len) = host.len().checked_sub(domain.len() + 1) else {
    return false;
  };
  let bytes = host.as_bytes();
  bytes.get(prefix_len) == Some(&b'.') && host[prefix_len + 1..].eq_ignore_ascii_case(domain)
}

/// Filters a decoded address list in-place, removing poisoned or private IPs.
pub fn filter_addr_li(host: &str, mut raw_li: AddrList) -> AddrList {
  raw_li.retain(|ip| is_sane_dns_ip(host, *ip));
  raw_li
}
