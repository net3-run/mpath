use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Transport scheme for a pinned RFC 8484 DoH upstream.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DohScheme {
  Https,
  Http,
}

impl DohScheme {
  #[must_use]
  pub const fn as_str(self) -> &'static str {
    match self {
      Self::Https => "https",
      Self::Http => "http",
    }
  }
}

/// Static bootstrap description of an RFC 8484 DoH upstream pinned to raw IPs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DohProviderSpec {
  pub label: &'static str,
  pub scheme: DohScheme,
  pub sni: &'static str,
  pub path: &'static str,
  pub port: u16,
  pub ip_li: &'static [IpAddr],
  pub is_cn: bool,
  pub group_id: u16,
}

const fn v4(a: u8, b: u8, c: u8, d: u8) -> IpAddr {
  IpAddr::V4(Ipv4Addr::new(a, b, c, d))
}

const fn v6(seg: [u16; 8]) -> IpAddr {
  IpAddr::V6(Ipv6Addr::new(
    seg[0], seg[1], seg[2], seg[3], seg[4], seg[5], seg[6], seg[7],
  ))
}

const ALIDNS_V6_IP_LI: &[IpAddr] = &[
  v6([0x2400, 0x3200, 0, 0, 0, 0, 0, 1]),
  v6([0x2400, 0x3200, 0xbaba, 0, 0, 0, 0, 1]),
];
const ALIDNS_V4_IP_LI: &[IpAddr] = &[v4(223, 5, 5, 5), v4(223, 6, 6, 6)];
const DNSPOD_V4_IP_LI: &[IpAddr] = &[v4(1, 12, 12, 12), v4(120, 53, 53, 53)];
const QIHOO_V4_IP_LI: &[IpAddr] = &[v4(101, 198, 193, 29), v4(101, 198, 192, 33)];
const CLOUDFLARE_V6_IP_LI: &[IpAddr] = &[v6([0x2606, 0x4700, 0x4700, 0, 0, 0, 0, 0x1111])];
const CLOUDFLARE_V4_IP_LI: &[IpAddr] = &[v4(1, 1, 1, 1), v4(1, 0, 0, 1)];
const GOOGLE_V6_IP_LI: &[IpAddr] = &[v6([0x2001, 0x4860, 0x4860, 0, 0, 0, 0, 0x8888])];
const GOOGLE_V4_IP_LI: &[IpAddr] = &[v4(8, 8, 8, 8), v4(8, 8, 4, 4)];
const QUAD9_V6_IP_LI: &[IpAddr] = &[v6([0x2620, 0x00fe, 0, 0, 0, 0, 0, 0x00fe])];
const QUAD9_V4_IP_LI: &[IpAddr] = &[v4(9, 9, 9, 9), v4(149, 112, 112, 112)];

/// Verified RFC 8484 bootstrap providers covering China domestic (AliDNS,
/// DNSPod, 360) and global anycast (Cloudflare, Google, Quad9) nodes.
pub const DEFAULT_PROVIDER_LI: &[DohProviderSpec] = &[
  DohProviderSpec {
    label: "alidns-v6",
    scheme: DohScheme::Https,
    sni: "dns.alidns.com",
    path: "/dns-query",
    port: 443,
    ip_li: ALIDNS_V6_IP_LI,
    is_cn: true,
    group_id: 1,
  },
  DohProviderSpec {
    label: "alidns-v4",
    scheme: DohScheme::Https,
    sni: "dns.alidns.com",
    path: "/dns-query",
    port: 443,
    ip_li: ALIDNS_V4_IP_LI,
    is_cn: true,
    group_id: 1,
  },
  DohProviderSpec {
    label: "dnspod-v4",
    scheme: DohScheme::Https,
    sni: "doh.pub",
    path: "/dns-query",
    port: 443,
    ip_li: DNSPOD_V4_IP_LI,
    is_cn: true,
    group_id: 2,
  },
  DohProviderSpec {
    label: "360-v4",
    scheme: DohScheme::Https,
    sni: "doh.360.cn",
    path: "/dns-query",
    port: 443,
    ip_li: QIHOO_V4_IP_LI,
    is_cn: true,
    group_id: 3,
  },
  DohProviderSpec {
    label: "cloudflare-v6",
    scheme: DohScheme::Https,
    sni: "cloudflare-dns.com",
    path: "/dns-query",
    port: 443,
    ip_li: CLOUDFLARE_V6_IP_LI,
    is_cn: false,
    group_id: 4,
  },
  DohProviderSpec {
    label: "cloudflare-v4",
    scheme: DohScheme::Https,
    sni: "cloudflare-dns.com",
    path: "/dns-query",
    port: 443,
    ip_li: CLOUDFLARE_V4_IP_LI,
    is_cn: false,
    group_id: 4,
  },
  DohProviderSpec {
    label: "google-v6",
    scheme: DohScheme::Https,
    sni: "dns.google",
    path: "/dns-query",
    port: 443,
    ip_li: GOOGLE_V6_IP_LI,
    is_cn: false,
    group_id: 5,
  },
  DohProviderSpec {
    label: "google-v4",
    scheme: DohScheme::Https,
    sni: "dns.google",
    path: "/dns-query",
    port: 443,
    ip_li: GOOGLE_V4_IP_LI,
    is_cn: false,
    group_id: 5,
  },
  DohProviderSpec {
    label: "quad9-v6",
    scheme: DohScheme::Https,
    sni: "dns.quad9.net",
    path: "/dns-query",
    port: 443,
    ip_li: QUAD9_V6_IP_LI,
    is_cn: false,
    group_id: 6,
  },
  DohProviderSpec {
    label: "quad9-v4",
    scheme: DohScheme::Https,
    sni: "dns.quad9.net",
    path: "/dns-query",
    port: 443,
    ip_li: QUAD9_V4_IP_LI,
    is_cn: false,
    group_id: 6,
  },
];
