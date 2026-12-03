use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket as StdUdpSocket};

use mpath_hio::HioUdpLink;
use mpath_link::{LinkAddr, is_public_ip, is_public_ipv4, is_public_ipv6};
use mpath_nat::NatType;
use mpath_punch::{Candidate, DualStackProfile, PunchProfile};

use super::PreparedDualPunch;

pub(super) fn reflexive_addr_li(prof_opt: Option<&PunchProfile>) -> Vec<SocketAddr> {
  prof_opt
    .map(|p| {
      p.candidate_li
        .iter()
        .filter(|c| c.reflexive)
        .filter_map(|c| c.addr.to_socket_addr().ok())
        .collect()
    })
    .unwrap_or_default()
}

/// Discovers the OS routing-chosen local source IP for reaching `remote_ip`.
#[must_use]
pub fn discover_local_ip(remote_ip: IpAddr) -> Option<IpAddr> {
  if remote_ip.is_unspecified() {
    return None;
  }
  let bind = if remote_ip.is_ipv6() {
    SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0)
  } else {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0)
  };
  let sock = StdUdpSocket::bind(bind).ok()?;
  sock.connect(SocketAddr::new(remote_ip, 9)).ok()?;
  let ip = sock.local_addr().ok()?.ip();
  (!ip.is_unspecified()).then_some(ip)
}

/// Inserts or upgrades a [`Candidate`] in `li`, deduplicating by address.
pub fn push_cand(li: &mut Vec<Candidate>, addr: LinkAddr, priority: u32, reflexive: bool) {
  if addr.port_hint == 0 {
    return;
  }
  if let Some(old) = li.iter_mut().find(|c| c.addr == addr) {
    if priority > old.priority {
      old.priority = priority;
      old.reflexive = reflexive;
    }
    return;
  }
  li.push(Candidate {
    addr,
    priority,
    reflexive,
  });
}

/// Extracts non-zero bound UDP ports from `link_li`.
#[must_use]
pub fn local_port_li(link_li: &[HioUdpLink]) -> Vec<u16> {
  link_li
    .iter()
    .filter_map(|l| {
      l.local()
        .to_socket_addr()
        .ok()
        .map(|sa| sa.port())
        .filter(|&p| p != 0)
    })
    .collect()
}

/// Appends `(ip, port)` candidates for every port in `port_li`.
pub fn push_ip_port_li(
  cand_li: &mut Vec<Candidate>,
  ip: IpAddr,
  port_li: &[u16],
  priority: u32,
  reflexive: bool,
) {
  for &port in port_li {
    push_cand(
      cand_li,
      LinkAddr::from_socket_addr(SocketAddr::new(ip, port)),
      priority,
      reflexive,
    );
  }
}

/// Inserts `(ip, port_li)` hint candidates into an optional [`PunchProfile`].
pub fn inject_hint_into_profile(
  prof: &mut Option<PunchProfile>,
  ip: IpAddr,
  port_li: &[u16],
  nonce: u64,
  priority: u32,
  reflexive: bool,
) {
  if port_li.is_empty() {
    return;
  }
  let target =
    prof.get_or_insert_with(|| PunchProfile::new(NatType::FullCone, 0, nonce, Vec::new()));
  push_ip_port_li(&mut target.candidate_li, ip, port_li, priority, reflexive);
}

/// Selects the lane slot of `prof` matching `ip`'s family and public/private scope.
pub(crate) fn profile_slot_mut(
  prof: &mut DualStackProfile,
  ip: IpAddr,
  public_lane: bool,
) -> &mut Option<PunchProfile> {
  match (public_lane, ip) {
    (true, IpAddr::V4(_)) => &mut prof.v4,
    (true, IpAddr::V6(_)) => &mut prof.v6,
    (false, IpAddr::V4(_)) => &mut prof.private_v4,
    (false, IpAddr::V6(_)) => &mut prof.private_v6,
  }
}

/// Applies a newly learned remote `peer_ip` to an already-prepared [`PreparedDualPunch`],
/// allowing STUN discovery to overlap concurrently with control-channel handshake.
pub fn inject_peer_hint_into_prepared(prep: &mut PreparedDualPunch, peer_ip: IpAddr, nonce: u64) {
  if peer_ip.is_loopback() {
    let mut v4_opt = None;
    let mut v6_opt = None;
    let p4 = local_port_li(&prep.pub_v4_li);
    let p6 = local_port_li(&prep.pub_v6_li);
    inject_hint_into_profile(
      &mut v4_opt,
      IpAddr::V4(Ipv4Addr::LOCALHOST),
      &p4,
      nonce,
      120,
      false,
    );
    inject_hint_into_profile(
      &mut v6_opt,
      IpAddr::V6(Ipv6Addr::LOCALHOST),
      &p6,
      nonce,
      120,
      false,
    );
    prep.local_prof = DualStackProfile {
      v4: v4_opt,
      v6: v6_opt,
      private_v4: None,
      private_v6: None,
    };
    return;
  }

  let mut inject_for_ip = |ip: IpAddr, prio: u32| {
    let public_lane = is_public_ip(ip);
    let link_li = match (public_lane, ip) {
      (true, IpAddr::V4(_)) => &prep.pub_v4_li,
      (true, IpAddr::V6(_)) => &prep.pub_v6_li,
      (false, IpAddr::V4(_)) => &prep.priv_v4_li,
      (false, IpAddr::V6(_)) => &prep.priv_v6_li,
    };
    let port_li = local_port_li(link_li);
    let slot = profile_slot_mut(&mut prep.local_prof, ip, public_lane);
    inject_hint_into_profile(slot, ip, &port_li, nonce, prio, false);
  };

  if let Some(hint_ip) = discover_local_ip(peer_ip) {
    inject_for_ip(hint_ip, 120);
  }
  if peer_ip.is_unspecified() {
    return;
  }
  inject_for_ip(peer_ip, 90);
}

/// Extracts all unique candidate UDP addresses across the four dual-stack lanes.
#[must_use]
pub fn extract_udp_addr_li(prof: &DualStackProfile) -> Vec<LinkAddr> {
  let mut out = Vec::new();
  for profile in [&prof.v4, &prof.v6, &prof.private_v4, &prof.private_v6]
    .into_iter()
    .flatten()
  {
    for c in &profile.candidate_li {
      if c.addr.port_hint != 0 && !out.contains(&c.addr) {
        out.push(c.addr);
      }
    }
  }
  out
}

/// Collects unique candidate TCP socket addresses pairing `peer_ip` and all
/// unique IPs advertised in `prof` with `tcp_v4_port` / `tcp_v6_port`.
#[must_use]
pub fn extract_tcp_addr_li(
  prof: &DualStackProfile,
  peer_ip: Option<IpAddr>,
  tcp_v4_port: u16,
  tcp_v6_port: u16,
) -> Vec<SocketAddr> {
  let mut out = Vec::new();
  let mut push_ip = |ip: IpAddr| {
    let port = if ip.is_ipv6() {
      tcp_v6_port
    } else {
      tcp_v4_port
    };
    if port == 0 {
      return;
    }
    let sa = SocketAddr::new(ip, port);
    if !out.contains(&sa) {
      out.push(sa);
    }
  };
  if let Some(ip) = peer_ip {
    push_ip(ip);
  }
  for profile in [&prof.v4, &prof.v6, &prof.private_v4, &prof.private_v6]
    .into_iter()
    .flatten()
  {
    for c in &profile.candidate_li {
      if let Ok(sa) = c.addr.to_socket_addr()
        && !sa.ip().is_unspecified()
      {
        push_ip(sa.ip());
      }
    }
  }
  out
}

#[must_use]
pub fn build_loopback_profile(link_li: &[HioUdpLink], nonce: u64) -> Option<PunchProfile> {
  if link_li.is_empty() {
    return None;
  }
  let mut cand_li = Vec::with_capacity(link_li.len());
  for link in link_li {
    push_cand(&mut cand_li, *link.local(), 100, false);
  }
  Some(PunchProfile::new(NatType::FullCone, 0, nonce, cand_li))
}

pub(super) fn build_private_v4_profile(
  port_li: &[u16],
  overlay_v4_li: &[Ipv4Addr],
  lan_v4_li: &[Ipv4Addr],
  hint_ip: Option<IpAddr>,
  nonce: u64,
) -> Option<PunchProfile> {
  if port_li.is_empty() {
    return None;
  }
  let mut cand_li = Vec::new();
  for &ip in overlay_v4_li {
    push_ip_port_li(&mut cand_li, IpAddr::V4(ip), port_li, 110, false);
  }
  for &ip in lan_v4_li {
    push_ip_port_li(&mut cand_li, IpAddr::V4(ip), port_li, 90, false);
  }
  if let Some(IpAddr::V4(h4)) = hint_ip
    && !is_public_ipv4(h4)
    && !h4.is_loopback()
  {
    push_ip_port_li(&mut cand_li, IpAddr::V4(h4), port_li, 100, false);
  }
  (!cand_li.is_empty()).then(|| PunchProfile::new(NatType::FullCone, 0, nonce, cand_li))
}

pub(super) fn build_private_v6_profile(
  port_li: &[u16],
  overlay_v6_li: &[Ipv6Addr],
  hint_ip: Option<IpAddr>,
  nonce: u64,
) -> Option<PunchProfile> {
  if port_li.is_empty() {
    return None;
  }
  let mut cand_li = Vec::new();
  for &ip in overlay_v6_li {
    push_ip_port_li(&mut cand_li, IpAddr::V6(ip), port_li, 115, false);
  }
  if let Some(IpAddr::V6(h6)) = hint_ip
    && !is_public_ipv6(h6)
    && !h6.is_loopback()
  {
    push_ip_port_li(&mut cand_li, IpAddr::V6(h6), port_li, 100, false);
  }
  (!cand_li.is_empty()).then(|| PunchProfile::new(NatType::FullCone, 0, nonce, cand_li))
}
