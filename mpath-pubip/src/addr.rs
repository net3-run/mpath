use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use ihash::hash64;

/// Address family selector for dual-stack discovery and punching.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum IpFamily {
  V4 = 4,
  V6 = 6,
}

/// Returns `true` when `ip` is a real globally routable public IPv4 address.
///
/// Rejects RFC 1918, Tailscale/CGNAT `100.64.0.0/10`, Clash/Mihomo fake-IP
/// `198.18.0.0/15`, loopback, link-local, documentation, multicast, and reserved ranges.
#[must_use]
pub const fn is_public_ipv4(ip: Ipv4Addr) -> bool {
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
  !(a == 0
    || a == 10
    || (a == 100 && (b & 0xC0) == 0x40)
    || (a == 172 && (b & 0xF0) == 0x10)
    || (a == 192 && b == 0 && (c == 0 || c == 2))
    || (a == 192 && b == 168)
    || (a == 198 && (b & 0xFE) == 0x12)
    || (a == 198 && b == 51 && c == 100)
    || (a == 203 && b == 0 && c == 113)
    || a >= 224)
}

/// Returns `true` when `ip` is a globally routable `2000::/3` public IPv6 unicast
/// address, excluding ULA (`fc00::/7`, including Tailscale `fd7a:115c:a1e0::/48`),
/// link-local (`fe80::/10`), Teredo (`2001::/32`), 6to4 (`2002::/16`), and documentation.
#[must_use]
pub const fn is_public_ipv6(ip: Ipv6Addr) -> bool {
  let seg = ip.segments();
  if (seg[0] & 0xE000) != 0x2000 {
    return false;
  }
  if seg[0] == 0x2001
    && (seg[1] == 0 || seg[1] == 2 || (seg[1] & 0xFFF0) == 0x0010 || seg[1] == 0x0db8)
  {
    return false;
  }
  if seg[0] == 0x2002 {
    return false;
  }
  true
}

/// Returns `true` for globally routable public IPv4 or IPv6 addresses.
#[must_use]
pub const fn is_public_ip(ip: IpAddr) -> bool {
  match ip {
    IpAddr::V4(v4) => is_public_ipv4(v4),
    IpAddr::V6(v6) => is_public_ipv6(v6),
  }
}

/// Returns `true` when `ip` belongs to a major mainland China IPv6 ISP/CERNET/cloud
/// allocation (`240e::/20`, `2409:8000::/20`, `2408:8000::/20`, `2001:da8::/32`,
/// `2402:f000::/32`, `2400:3200::/32`, `2402:4e00::/32`).
#[must_use]
pub const fn is_cn_ipv6(ip: Ipv6Addr) -> bool {
  let [s0, s1, ..] = ip.segments();
  // China Telecom 240e::/20
  if s0 == 0x240e && (s1 & 0xF000) == 0x0000 {
    return true;
  }
  // China Mobile 2409:8000::/20, China Unicom 2408:8000::/20
  if (s0 == 0x2409 || s0 == 0x2408) && (s1 & 0xF000) == 0x8000 {
    return true;
  }
  // CERNET / Tsinghua CERNET2 / AliCloud / TencentCloud
  matches!(
    (s0, s1),
    (0x2001, 0x0da8) | (0x2402, 0xf000) | (0x2400, 0x3200) | (0x2402, 0x4e00)
  )
}

fn eq_ignore_ascii_any(name: &str, li: &[&str]) -> bool {
  li.iter().any(|item| name.eq_ignore_ascii_case(item))
}

fn starts_with_ignore_ascii_any(name: &str, prefix_li: &[&str]) -> bool {
  let bytes = name.as_bytes();
  prefix_li.iter().any(|prefix| {
    let pb = prefix.as_bytes();
    bytes.len() >= pb.len() && bytes[..pb.len()].eq_ignore_ascii_case(pb)
  })
}

const VIRTUAL_EXACT_LI: &[&str] = &["lo", "lo0", "meta", "mihomo", "clash"];
const OVERLAY_PREFIX_LI: &[&str] = &[
  "tailscale",
  "ts",
  "utun",
  "tun",
  "wg",
  "zt",
  "zerotier",
  "nebula",
  "easytier",
];
const VIRTUAL_ONLY_PREFIX_LI: &[&str] = &[
  "tap", "docker", "br-", "veth", "virbr", "cni", "flannel", "podman", "kube", "dummy", "ifb",
  "sit", "ip6tnl", "gre",
];
const OVERLAY_DENY_PREFIX_LI: &[&str] = &[
  "lo", "docker", "br-", "veth", "virbr", "cni", "flannel", "podman", "kube", "clash", "mihomo",
  "meta", "sing",
];

/// Returns `true` when `name` identifies a loopback, VPN, overlay, tunnel, or
/// container virtual network interface rather than a physical WAN/LAN NIC.
#[must_use]
pub fn is_virtual_iface(name: &str) -> bool {
  eq_ignore_ascii_any(name, VIRTUAL_EXACT_LI)
    || starts_with_ignore_ascii_any(name, OVERLAY_PREFIX_LI)
    || starts_with_ignore_ascii_any(name, VIRTUAL_ONLY_PREFIX_LI)
}

/// Returns `true` when `name` identifies a VPN/overlay tunnel interface
/// (`tailscale*`, `ts*`, `wg*`, `utun*`, `tun*`, `zt*`, `zerotier*`, `nebula*`,
/// `easytier*`), matched case-insensitively without heap allocation.
///
/// Container, proxy, bridge and loopback names always return `false`.
#[must_use]
pub fn is_overlay_iface(name: &str) -> bool {
  !starts_with_ignore_ascii_any(name, OVERLAY_DENY_PREFIX_LI)
    && starts_with_ignore_ascii_any(name, OVERLAY_PREFIX_LI)
}

/// Returns `true` when `ip` is a plausible overlay tunnel IPv4 address.
///
/// Accepts RFC 6598 CGNAT `100.64.0.0/10` (Tailscale, carrier-grade NAT) and
/// RFC 1918 private ranges. Strictly rejects Clash/Mihomo fake-IP `198.18.0.0/15`,
/// loopback, link-local `169.254.0.0/16`, multicast, broadcast, and unspecified.
#[must_use]
pub const fn is_overlay_ipv4(ip: Ipv4Addr) -> bool {
  let [a, b, ..] = ip.octets();
  if ip.is_unspecified()
    || ip.is_loopback()
    || ip.is_link_local()
    || ip.is_multicast()
    || ip.is_broadcast()
  {
    return false;
  }
  if a == 198 && (b & 0xFE) == 0x12 {
    return false;
  }
  if a == 100 && (b & 0xC0) == 0x40 {
    return true;
  }
  a == 10 || (a == 172 && (b & 0xF0) == 0x10) || (a == 192 && b == 168)
}

/// Returns `true` when `ip` is a plausible overlay tunnel IPv6 address.
///
/// Accepts ULA `fc00::/7`, including Tailscale `fd7a:115c:a1e0::/48`. Strictly
/// rejects loopback, link-local `fe80::/10`, multicast, and unspecified.
#[must_use]
pub const fn is_overlay_ipv6(ip: Ipv6Addr) -> bool {
  let seg = ip.segments();
  // Reject unspecified `::` and loopback `::1` without const trait equality.
  let head_zero =
    seg[0] == 0 && seg[1] == 0 && seg[2] == 0 && seg[3] == 0 && seg[4] == 0 && seg[5] == 0;
  if head_zero && seg[6] == 0 && (seg[7] == 0 || seg[7] == 1) {
    return false;
  }
  if (seg[0] & 0xFF00) == 0xFF00 || (seg[0] & 0xFFC0) == 0xFE80 {
    return false;
  }
  (seg[0] & 0xFE00) == 0xFC00
}

/// Snapshot of physical non-virtual local network interfaces and addresses.
///
/// `public_v4_li` / `public_v6_li` only carry globally routable WAN addresses;
/// overlay tunnel addresses are kept apart in `overlay_v4_li` / `overlay_v6_li`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalNetInfo {
  pub public_v4_li: Vec<Ipv4Addr>,
  pub public_v6_li: Vec<Ipv6Addr>,
  pub overlay_v4_li: Vec<Ipv4Addr>,
  pub overlay_v6_li: Vec<Ipv6Addr>,
  pub lan_v4_li: Vec<Ipv4Addr>,
  pub has_non_loopback_up: bool,
  pub fingerprint: u64,
}

impl LocalNetInfo {
  pub(crate) fn finalize(&mut self) {
    self.public_v4_li.sort_unstable();
    self.public_v4_li.dedup();
    self.public_v6_li.sort_unstable();
    self.public_v6_li.dedup();
    self.overlay_v4_li.sort_unstable();
    self.overlay_v4_li.dedup();
    self.overlay_v6_li.sort_unstable();
    self.overlay_v6_li.dedup();
    self.lan_v4_li.sort_unstable();
    self.lan_v4_li.dedup();

    let v4_cnt = self.public_v4_li.len() + self.overlay_v4_li.len() + self.lan_v4_li.len();
    let v6_cnt = self.public_v6_li.len() + self.overlay_v6_li.len();
    let mut raw = Vec::with_capacity(1 + v4_cnt * 4 + v6_cnt * 16);
    raw.push(u8::from(self.has_non_loopback_up));
    for v4 in &self.public_v4_li {
      raw.extend_from_slice(&v4.octets());
    }
    for v4 in &self.overlay_v4_li {
      raw.extend_from_slice(&v4.octets());
    }
    for v6 in &self.public_v6_li {
      raw.extend_from_slice(&v6.octets());
    }
    for v6 in &self.overlay_v6_li {
      raw.extend_from_slice(&v6.octets());
    }
    for lan in &self.lan_v4_li {
      raw.extend_from_slice(&lan.octets());
    }
    self.fingerprint = hash64(&raw);
  }
}

/// Enumerates local active interfaces, extracting real public IPv4/IPv6 WAN addresses,
/// RFC1918 LAN IPv4 addresses, and overlay tunnel addresses into separate lists.
///
/// Overlay interfaces (Tailscale, WireGuard, utun, ZeroTier, Nebula, EasyTier) never
/// leak into the public/LAN lists; container and proxy interfaces are skipped entirely.
#[must_use]
pub fn scan_local_iface_li() -> LocalNetInfo {
  scan_local_iface_li_impl()
}

#[cfg(unix)]
fn scan_local_iface_li_impl() -> LocalNetInfo {
  use std::{ffi::CStr, ptr::null_mut};

  struct IfAddrsGuard(*mut libc::ifaddrs);
  impl Drop for IfAddrsGuard {
    fn drop(&mut self) {
      if !self.0.is_null() {
        // SAFETY: `self.0` was allocated by `libc::getifaddrs` and is freed once here.
        unsafe { libc::freeifaddrs(self.0) };
      }
    }
  }

  let mut out = LocalNetInfo::default();
  let mut head: *mut libc::ifaddrs = null_mut();
  // SAFETY: `head` is valid stack pointer initialized before `getifaddrs`.
  if unsafe { libc::getifaddrs(&raw mut head) } != 0 || head.is_null() {
    out.finalize();
    return out;
  }
  let _guard = IfAddrsGuard(head);

  let required = (libc::IFF_UP | libc::IFF_RUNNING) as u32;
  let loopback = libc::IFF_LOOPBACK as u32;
  let mut cur = head;
  while !cur.is_null() {
    // SAFETY: `cur` walks the valid linked list returned by `getifaddrs` until null.
    let ifa = unsafe { &*cur };
    cur = ifa.ifa_next;

    if (ifa.ifa_flags & required) != required || (ifa.ifa_flags & loopback) != 0 {
      continue;
    }
    if ifa.ifa_name.is_null() || ifa.ifa_addr.is_null() {
      continue;
    }
    // SAFETY: `ifa_name` is a non-null NUL-terminated kernel interface name.
    let name = unsafe { CStr::from_ptr(ifa.ifa_name) }.to_string_lossy();
    let is_overlay = is_overlay_iface(&name);
    if !is_overlay && is_virtual_iface(&name) {
      continue;
    }
    out.has_non_loopback_up = true;

    // SAFETY: `ifa_addr` is non-null and its `sa_family` discriminates the sockaddr layout.
    let family = unsafe { (*ifa.ifa_addr).sa_family } as i32;
    if family == libc::AF_INET {
      // SAFETY: `sa_family == AF_INET` guarantees a properly populated `sockaddr_in`.
      let sa = unsafe { &*ifa.ifa_addr.cast::<libc::sockaddr_in>() };
      let v4 = Ipv4Addr::from(u32::from_be(sa.sin_addr.s_addr));
      if is_overlay {
        if is_overlay_ipv4(v4) {
          out.overlay_v4_li.push(v4);
        }
      } else if is_public_ipv4(v4) {
        out.public_v4_li.push(v4);
      } else if v4.is_private() {
        out.lan_v4_li.push(v4);
      }
    } else if family == libc::AF_INET6 {
      // SAFETY: `sa_family == AF_INET6` guarantees a properly populated `sockaddr_in6`.
      let sa6 = unsafe { &*ifa.ifa_addr.cast::<libc::sockaddr_in6>() };
      let v6 = Ipv6Addr::from(sa6.sin6_addr.s6_addr);
      if is_overlay {
        if is_overlay_ipv6(v6) {
          out.overlay_v6_li.push(v6);
        }
      } else if is_public_ipv6(v6) {
        out.public_v6_li.push(v6);
      }
    }
  }

  out.finalize();
  out
}

#[cfg(not(unix))]
fn scan_local_iface_li_impl() -> LocalNetInfo {
  let mut out = LocalNetInfo {
    has_non_loopback_up: true,
    ..LocalNetInfo::default()
  };
  out.finalize();
  out
}
