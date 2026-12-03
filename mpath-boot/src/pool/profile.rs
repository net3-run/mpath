use std::net::{IpAddr, SocketAddr};

use mpath_link::{LinkAddr, is_public_ipv4, is_public_ipv6};
use mpath_nat::NatType;
use mpath_pubip::{LocalNetInfo, PubIpSnapshot};
use mpath_punch::{DualStackProfile, PunchProfile};

use super::cand::{build_private_v4_profile, build_private_v6_profile, push_cand, push_ip_port_li};

pub(super) struct DualPortSpec<'a> {
  pub v4_port_li: &'a [u16],
  pub v6_port_li: &'a [u16],
  pub priv_v4_port_li: &'a [u16],
  pub priv_v6_port_li: &'a [u16],
  pub stun_v4_mapped: &'a [SocketAddr],
  pub stun_v6_mapped: &'a [SocketAddr],
  pub snap: &'a PubIpSnapshot,
  pub local_net: &'a LocalNetInfo,
  pub hint_ip: Option<IpAddr>,
  pub nonce: u64,
}

pub(super) fn build_dual_profile(spec: &DualPortSpec<'_>) -> DualStackProfile {
  let DualPortSpec {
    v4_port_li,
    v6_port_li,
    priv_v4_port_li,
    priv_v6_port_li,
    stun_v4_mapped,
    stun_v6_mapped,
    snap,
    local_net,
    hint_ip,
    nonce,
  } = *spec;
  let v4_prof = if v4_port_li.is_empty() {
    None
  } else {
    let mut cand_li = Vec::new();
    for &sa in stun_v4_mapped {
      push_cand(&mut cand_li, LinkAddr::from_socket_addr(sa), 120, true);
    }
    if let Some(pub4) = snap.v4
      && is_public_ipv4(pub4)
    {
      push_ip_port_li(&mut cand_li, IpAddr::V4(pub4), v4_port_li, 110, true);
    }
    for &pub4 in &local_net.public_v4_li {
      push_ip_port_li(&mut cand_li, IpAddr::V4(pub4), v4_port_li, 100, false);
    }
    if let Some(IpAddr::V4(h4)) = hint_ip
      && is_public_ipv4(h4)
    {
      push_ip_port_li(&mut cand_li, IpAddr::V4(h4), v4_port_li, 60, false);
    }
    let nat = if snap.nat_v4 == NatType::Unknown {
      NatType::PortRestricted
    } else {
      snap.nat_v4
    };
    Some(PunchProfile::new(nat, snap.stride_v4, nonce, cand_li))
  };

  let v6_prof = if v6_port_li.is_empty() {
    None
  } else {
    let mut cand_li = Vec::new();
    for &sa in stun_v6_mapped {
      push_cand(&mut cand_li, LinkAddr::from_socket_addr(sa), 130, true);
    }
    if let Some(pub6) = snap.v6
      && is_public_ipv6(pub6)
    {
      push_ip_port_li(&mut cand_li, IpAddr::V6(pub6), v6_port_li, 125, true);
    }
    for &pub6 in &local_net.public_v6_li {
      push_ip_port_li(&mut cand_li, IpAddr::V6(pub6), v6_port_li, 120, false);
    }
    if let Some(IpAddr::V6(h6)) = hint_ip
      && is_public_ipv6(h6)
    {
      push_ip_port_li(&mut cand_li, IpAddr::V6(h6), v6_port_li, 60, false);
    }
    let nat = if snap.nat_v6 == NatType::Unknown {
      if !local_net.public_v6_li.is_empty() {
        NatType::OpenInternet
      } else {
        NatType::PortRestricted
      }
    } else {
      snap.nat_v6
    };
    Some(PunchProfile::new(nat, 0, nonce, cand_li))
  };

  let private_v4 = build_private_v4_profile(
    priv_v4_port_li,
    &local_net.overlay_v4_li,
    &local_net.lan_v4_li,
    hint_ip,
    nonce,
  );
  let private_v6 =
    build_private_v6_profile(priv_v6_port_li, &local_net.overlay_v6_li, hint_ip, nonce);

  DualStackProfile {
    v4: v4_prof,
    v6: v6_prof,
    private_v4,
    private_v6,
  }
}
