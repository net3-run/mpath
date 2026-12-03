use std::net::{IpAddr, SocketAddr};

use hio::try_current_driver;
use mpath_hio::HioUdpLink;
use mpath_link::is_public_ip;
use mpath_nat::NatType;
use mpath_pubip::{LocalNetInfo, PubIpSnapshot, current as current_pubip, scan_local_iface_li};
use mpath_punch::{DualStackProfile, PunchProfile};

use crate::portmap::{
  GATEWAY_PORT, GatewayLease, GatewayLeaseCfg, GatewayWire, PortMapSnapshot,
  discover_default_gateway,
};

mod bind;
mod cand;
mod profile;
mod stun;

pub use bind::{bind_multi_lane_udp_pool, bind_pool_best_effort, prepare_dual_stack_punch};
pub(crate) use cand::profile_slot_mut;
use cand::reflexive_addr_li;
pub use cand::{
  discover_local_ip, extract_tcp_addr_li, extract_udp_addr_li, inject_hint_into_profile,
  inject_peer_hint_into_prepared, local_port_li, push_cand, push_ip_port_li,
};
use profile::{DualPortSpec, build_dual_profile};
pub use stun::fast_pubip_snapshot;

/// Initial MTU hint used on private/overlay lanes so Tunnel overhead stays safe.
pub const OVERLAY_INITIAL_MTU: u16 = 1200;

/// Four bound UDP link pools spanning public v4/v6 and private/overlay v4/v6.
pub struct BoundUdpPool {
  pub pub_v4_li: Vec<HioUdpLink>,
  pub pub_v6_li: Vec<HioUdpLink>,
  pub priv_v4_li: Vec<HioUdpLink>,
  pub priv_v6_li: Vec<HioUdpLink>,
}

/// Prepared local candidates alongside bound UDP sockets ready for NAT punching.
pub struct PreparedDualPunch {
  pub local_prof: DualStackProfile,
  pub pub_v4_li: Vec<HioUdpLink>,
  pub pub_v6_li: Vec<HioUdpLink>,
  pub priv_v4_li: Vec<HioUdpLink>,
  pub priv_v6_li: Vec<HioUdpLink>,
}

/// Port inventory shared by [`SharedBootPool::new`] and [`SharedBootPool::from_parts`].
#[derive(Clone, Debug, Default)]
pub struct BootPortSpec {
  pub udp_v4_port_li: Vec<u16>,
  pub udp_v6_port_li: Vec<u16>,
  pub priv_v4_port_li: Vec<u16>,
  pub priv_v6_port_li: Vec<u16>,
  pub tcp_v4_port: u16,
  pub tcp_v6_port: u16,
}

/// Cached STUN and local-interface view reused across shared daemon sessions (<0.1ms setup).
pub struct SharedBootPool {
  port_spec: BootPortSpec,
  stun_v4_mapped: Vec<SocketAddr>,
  stun_v6_mapped: Vec<SocketAddr>,
  snap: PubIpSnapshot,
  local_net: LocalNetInfo,
  lease: Option<GatewayLease>,
}

impl SharedBootPool {
  /// Initializes cached public/local interface metadata from pre-bound shared ports.
  pub async fn new(port_spec: BootPortSpec) -> Self {
    let (snap, local_net) = Self::fetch_refresh().await;
    let lease = spawn_gateway_lease(&port_spec);
    Self {
      port_spec,
      stun_v4_mapped: Vec::new(),
      stun_v6_mapped: Vec::new(),
      snap,
      local_net,
      lease,
    }
  }

  /// Creates an instance directly from a startup [`PreparedDualPunch`], preserving NAT-mapped ports.
  #[must_use]
  pub fn from_prepared(prep: &PreparedDualPunch, tcp_v4_port: u16, tcp_v6_port: u16) -> Self {
    let stun_v4_mapped = reflexive_addr_li(prep.local_prof.v4.as_ref());
    let stun_v6_mapped = reflexive_addr_li(prep.local_prof.v6.as_ref());
    let local_net = scan_local_iface_li();
    let snap = current_pubip().unwrap_or_default();
    let port_spec = BootPortSpec {
      udp_v4_port_li: local_port_li(&prep.pub_v4_li),
      udp_v6_port_li: local_port_li(&prep.pub_v6_li),
      priv_v4_port_li: local_port_li(&prep.priv_v4_li),
      priv_v6_port_li: local_port_li(&prep.priv_v6_li),
      tcp_v4_port,
      tcp_v6_port,
    };
    let lease = spawn_gateway_lease(&port_spec);
    Self {
      port_spec,
      stun_v4_mapped,
      stun_v6_mapped,
      snap,
      local_net,
      lease,
    }
  }

  /// Creates an instance from pre-seeded snapshot (useful for deterministic unit tests).
  #[must_use]
  pub fn from_parts(port_spec: BootPortSpec, snap: PubIpSnapshot, local_net: LocalNetInfo) -> Self {
    Self {
      port_spec,
      stun_v4_mapped: Vec::new(),
      stun_v6_mapped: Vec::new(),
      snap,
      local_net,
      lease: None,
    }
  }

  #[must_use]
  pub const fn tcp_port(&self) -> u16 {
    self.port_spec.tcp_v4_port
  }

  #[must_use]
  pub const fn tcp_v6_port(&self) -> u16 {
    self.port_spec.tcp_v6_port
  }

  /// Latest gateway leases, or an empty snapshot when no gateway was found.
  #[must_use]
  pub fn gateway_lease(&self) -> PortMapSnapshot {
    self
      .lease
      .as_ref()
      .map(GatewayLease::snapshot)
      .unwrap_or_default()
  }

  /// Fetches fresh public IP snapshot and local interface info without holding any lock.
  pub async fn fetch_refresh() -> (PubIpSnapshot, LocalNetInfo) {
    let snap = fast_pubip_snapshot().await;
    let local_net = scan_local_iface_li();
    (snap, local_net)
  }

  /// Applies refreshed public IP snapshot and interface info while preserving bound socket NAT mappings.
  pub fn apply_refresh(&mut self, snap: PubIpSnapshot, local_net: LocalNetInfo) {
    self.snap = snap;
    self.local_net = local_net;
  }

  /// Builds a dual-stack server [`DualStackProfile`] immediately without cold STUN delay.
  #[must_use]
  pub fn build_profile(&self, nonce: u64, peer_visible_ip: Option<IpAddr>) -> DualStackProfile {
    if let Some(vis_ip) = peer_visible_ip
      && vis_ip.is_loopback()
    {
      let port_li = if vis_ip.is_ipv6() {
        &self.port_spec.udp_v6_port_li
      } else {
        &self.port_spec.udp_v4_port_li
      };
      let mut cand_li = Vec::with_capacity(port_li.len());
      push_ip_port_li(&mut cand_li, vis_ip, port_li, 120, false);
      let prof =
        (!cand_li.is_empty()).then(|| PunchProfile::new(NatType::FullCone, 0, nonce, cand_li));
      return if vis_ip.is_ipv6() {
        DualStackProfile {
          v6: prof,
          ..DualStackProfile::default()
        }
      } else {
        DualStackProfile {
          v4: prof,
          ..DualStackProfile::default()
        }
      };
    }

    let hint_ip = peer_visible_ip.and_then(discover_local_ip);
    let mut prof = build_dual_profile(&DualPortSpec {
      v4_port_li: &self.port_spec.udp_v4_port_li,
      v6_port_li: &self.port_spec.udp_v6_port_li,
      priv_v4_port_li: &self.port_spec.priv_v4_port_li,
      priv_v6_port_li: &self.port_spec.priv_v6_port_li,
      stun_v4_mapped: &self.stun_v4_mapped,
      stun_v6_mapped: &self.stun_v6_mapped,
      snap: &self.snap,
      local_net: &self.local_net,
      hint_ip,
      nonce,
    });
    if let Some(sa) = self.gateway_lease().udp_public_addr(self.snap.v4)
      && is_public_ip(sa.ip())
    {
      inject_hint_into_profile(&mut prof.v4, sa.ip(), &[sa.port()], nonce, 115, true);
    }
    if let Some(vis_ip) = peer_visible_ip {
      let public_lane = is_public_ip(vis_ip) || vis_ip.is_loopback();
      let port_li = match (public_lane, vis_ip) {
        (true, IpAddr::V4(_)) => &self.port_spec.udp_v4_port_li,
        (true, IpAddr::V6(_)) => &self.port_spec.udp_v6_port_li,
        (false, IpAddr::V4(_)) => &self.port_spec.priv_v4_port_li,
        (false, IpAddr::V6(_)) => &self.port_spec.priv_v6_port_li,
      };
      let slot = profile_slot_mut(&mut prof, vis_ip, public_lane);
      inject_hint_into_profile(slot, vis_ip, port_li, nonce, 100, public_lane);
    }
    prof
  }
}

fn spawn_gateway_lease(port_spec: &BootPortSpec) -> Option<GatewayLease> {
  let _ = try_current_driver()?;
  let gateway = discover_default_gateway()?;
  let udp_internal_port = port_spec.udp_v4_port_li.first().copied().unwrap_or(0);
  if udp_internal_port == 0 && port_spec.tcp_v4_port == 0 {
    return None;
  }
  GatewayLease::spawn(GatewayLeaseCfg {
    gateway: SocketAddr::new(IpAddr::V4(gateway), GATEWAY_PORT),
    wire: GatewayWire::NatPmp,
    udp_internal_port,
    tcp_internal_port: port_spec.tcp_v4_port,
    renew_override: None,
  })
}
