use std::{
  cell::RefCell,
  mem,
  net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket as StdUdpSocket},
  rc::Rc,
  time::{Duration, Instant},
};

use mpath_link::LinkAddr;
use mpath_nat::NatType;
use mpath_pubip::{
  BUILTIN_STUN_V4_LI, BUILTIN_STUN_V6_LI, HedgedCfg, LocalNetInfo, PubIpCfg, PubIpService,
  PubIpSnapshot, current as current_pubip, is_public_ip, is_public_ipv4, is_public_ipv6,
  reflect_udp_socket, scan_local_iface_li,
};
use mpath_punch::{Candidate, DualStackProfile, PunchProfile};
use mpath_qio::QioUdpLink;
use qio::{spawn_local, sync::Notify};

use crate::Result;

/// Initial MTU hint used on private/overlay lanes so Tunnel overhead stays safe.
pub const OVERLAY_INITIAL_MTU: u16 = 1200;

/// Four bound UDP link pools spanning public v4/v6 and private/overlay v4/v6.
pub struct BoundUdpPool {
  pub pub_v4_li: Vec<QioUdpLink>,
  pub pub_v6_li: Vec<QioUdpLink>,
  pub priv_v4_li: Vec<QioUdpLink>,
  pub priv_v6_li: Vec<QioUdpLink>,
}

/// Prepared local candidates alongside bound UDP sockets ready for NAT punching.
pub struct PreparedDualPunch {
  pub local_prof: DualStackProfile,
  pub pub_v4_li: Vec<QioUdpLink>,
  pub pub_v6_li: Vec<QioUdpLink>,
  pub priv_v4_li: Vec<QioUdpLink>,
  pub priv_v6_li: Vec<QioUdpLink>,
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
  refreshed_at: Instant,
}

fn reflexive_addrs(prof_opt: Option<&PunchProfile>) -> Vec<SocketAddr> {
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

impl SharedBootPool {
  /// Initializes cached public/local interface metadata from pre-bound shared ports.
  pub async fn new(port_spec: BootPortSpec) -> Self {
    let snap = fast_pubip_snapshot().await;
    let local_net = scan_local_iface_li();
    Self {
      port_spec,
      stun_v4_mapped: Vec::new(),
      stun_v6_mapped: Vec::new(),
      snap,
      local_net,
      refreshed_at: Instant::now(),
    }
  }

  /// Creates an instance directly from a startup [`PreparedDualPunch`], preserving NAT-mapped ports.
  #[must_use]
  pub fn from_prepared(prep: &PreparedDualPunch, tcp_v4_port: u16, tcp_v6_port: u16) -> Self {
    let stun_v4_mapped = reflexive_addrs(prep.local_prof.v4.as_ref());
    let stun_v6_mapped = reflexive_addrs(prep.local_prof.v6.as_ref());
    let local_net = scan_local_iface_li();
    let snap = current_pubip().unwrap_or_default();
    Self {
      port_spec: BootPortSpec {
        udp_v4_port_li: local_port_li(&prep.pub_v4_li),
        udp_v6_port_li: local_port_li(&prep.pub_v6_li),
        priv_v4_port_li: local_port_li(&prep.priv_v4_li),
        priv_v6_port_li: local_port_li(&prep.priv_v6_li),
        tcp_v4_port,
        tcp_v6_port,
      },
      stun_v4_mapped,
      stun_v6_mapped,
      snap,
      local_net,
      refreshed_at: Instant::now(),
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
      refreshed_at: Instant::now(),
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
    self.refreshed_at = Instant::now();
  }

  /// Refreshes cached public IP and interface info if stale past `max_age`.
  pub async fn refresh_if_stale(&mut self, max_age: Duration) {
    if Instant::now().saturating_duration_since(self.refreshed_at) < max_age {
      return;
    }
    let (snap, local_net) = Self::fetch_refresh().await;
    self.apply_refresh(snap, local_net);
  }

  /// Builds a dual-stack server [`DualStackProfile`] immediately without cold STUN delay.
  #[must_use]
  pub fn build_profile(&self, nonce: u64, peer_visible_ip: Option<IpAddr>) -> DualStackProfile {
    if let Some(vis_ip) = peer_visible_ip
      && vis_ip.is_loopback()
    {
      let (v4, v6) = match vis_ip {
        IpAddr::V4(_) => {
          let mut cand_li = Vec::new();
          push_ip_ports(
            &mut cand_li,
            vis_ip,
            &self.port_spec.udp_v4_port_li,
            120,
            false,
          );
          (
            (!cand_li.is_empty()).then(|| PunchProfile::new(NatType::FullCone, 0, nonce, cand_li)),
            None,
          )
        }
        IpAddr::V6(_) => {
          let mut cand_li = Vec::new();
          push_ip_ports(
            &mut cand_li,
            vis_ip,
            &self.port_spec.udp_v6_port_li,
            120,
            false,
          );
          (
            None,
            (!cand_li.is_empty()).then(|| PunchProfile::new(NatType::FullCone, 0, nonce, cand_li)),
          )
        }
      };
      return DualStackProfile {
        v4,
        v6,
        private_v4: None,
        private_v6: None,
      };
    }

    let hint_ip = peer_visible_ip.and_then(discover_local_ip);
    let mut prof = build_dual_profile_from_ports(&DualPortSpec {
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
    if let Some(vis_ip) = peer_visible_ip {
      if is_public_ip(vis_ip) || vis_ip.is_loopback() {
        match vis_ip {
          IpAddr::V4(_) => inject_hint_into_profile(
            &mut prof.v4,
            vis_ip,
            &self.port_spec.udp_v4_port_li,
            nonce,
            100,
            true,
          ),
          IpAddr::V6(_) => inject_hint_into_profile(
            &mut prof.v6,
            vis_ip,
            &self.port_spec.udp_v6_port_li,
            nonce,
            100,
            true,
          ),
        }
      } else {
        match vis_ip {
          IpAddr::V4(_) => inject_hint_into_profile(
            &mut prof.private_v4,
            vis_ip,
            &self.port_spec.priv_v4_port_li,
            nonce,
            100,
            false,
          ),
          IpAddr::V6(_) => inject_hint_into_profile(
            &mut prof.private_v6,
            vis_ip,
            &self.port_spec.priv_v6_port_li,
            nonce,
            100,
            false,
          ),
        }
      }
    }
    prof
  }
}

/// Discovers the OS routing-chosen local source IP for reaching `remote_ip`.
#[must_use]
pub fn discover_local_ip(remote_ip: IpAddr) -> Option<IpAddr> {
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
pub fn local_port_li(link_li: &[QioUdpLink]) -> Vec<u16> {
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
pub fn push_ip_ports(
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
  push_ip_ports(&mut target.candidate_li, ip, port_li, priority, reflexive);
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
    if is_public_ip(ip) {
      match ip {
        IpAddr::V4(_) => {
          let port_li = local_port_li(&prep.pub_v4_li);
          inject_hint_into_profile(&mut prep.local_prof.v4, ip, &port_li, nonce, prio, false);
        }
        IpAddr::V6(_) => {
          let port_li = local_port_li(&prep.pub_v6_li);
          inject_hint_into_profile(&mut prep.local_prof.v6, ip, &port_li, nonce, prio, false);
        }
      }
    } else {
      match ip {
        IpAddr::V4(_) => {
          let port_li = local_port_li(&prep.priv_v4_li);
          inject_hint_into_profile(
            &mut prep.local_prof.private_v4,
            ip,
            &port_li,
            nonce,
            prio,
            false,
          );
        }
        IpAddr::V6(_) => {
          let port_li = local_port_li(&prep.priv_v6_li);
          inject_hint_into_profile(
            &mut prep.local_prof.private_v6,
            ip,
            &port_li,
            nonce,
            prio,
            false,
          );
        }
      }
    }
  };

  if let Some(hint_ip) = discover_local_ip(peer_ip) {
    inject_for_ip(hint_ip, 120);
  }
  if peer_ip.is_unspecified() {
    return;
  }
  inject_for_ip(peer_ip, 90);
}

/// Best-effort bind of `cnt` UDP sockets on `ip` with optional MTU override.
#[must_use]
pub fn bind_pool_best_effort(ip: IpAddr, cnt: usize, mtu_hint: u16) -> Vec<QioUdpLink> {
  if cnt == 0 {
    return Vec::new();
  }
  let li = QioUdpLink::bind_pool(SocketAddr::new(ip, 0), cnt).unwrap_or_default();
  if mtu_hint > 0 {
    li.into_iter().map(|link| link.with_mtu(mtu_hint)).collect()
  } else {
    li
  }
}

/// Binds public v4/v6 and private/overlay v4/v6 UDP socket pools (or single loopback pool).
pub fn bind_multi_lane_udp_pool(
  tcp_only: bool,
  port_cnt: usize,
  loopback_ip: Option<IpAddr>,
) -> Result<BoundUdpPool> {
  if tcp_only {
    return Ok(BoundUdpPool {
      pub_v4_li: Vec::new(),
      pub_v6_li: Vec::new(),
      priv_v4_li: Vec::new(),
      priv_v6_li: Vec::new(),
    });
  }
  if let Some(ip) = loopback_ip.filter(|ip| ip.is_loopback()) {
    let pool = QioUdpLink::bind_pool(SocketAddr::new(ip, 0), port_cnt)?;
    return if ip.is_ipv6() {
      Ok(BoundUdpPool {
        pub_v4_li: Vec::new(),
        pub_v6_li: pool,
        priv_v4_li: Vec::new(),
        priv_v6_li: Vec::new(),
      })
    } else {
      Ok(BoundUdpPool {
        pub_v4_li: pool,
        pub_v6_li: Vec::new(),
        priv_v4_li: Vec::new(),
        priv_v6_li: Vec::new(),
      })
    };
  }
  let priv_cnt = port_cnt.min(2);
  Ok(BoundUdpPool {
    pub_v4_li: bind_pool_best_effort(IpAddr::V4(Ipv4Addr::UNSPECIFIED), port_cnt, 0),
    pub_v6_li: bind_pool_best_effort(IpAddr::V6(Ipv6Addr::UNSPECIFIED), port_cnt, 0),
    priv_v4_li: bind_pool_best_effort(
      IpAddr::V4(Ipv4Addr::UNSPECIFIED),
      priv_cnt,
      OVERLAY_INITIAL_MTU,
    ),
    priv_v6_li: bind_pool_best_effort(
      IpAddr::V6(Ipv6Addr::UNSPECIFIED),
      priv_cnt,
      OVERLAY_INITIAL_MTU,
    ),
  })
}

/// Reflects all sockets in `link_li` concurrently against public STUN responders.
pub async fn reflect_pool_stun(
  link_li: Vec<QioUdpLink>,
  stun_li: Vec<SocketAddr>,
  wait: Duration,
) -> (Vec<QioUdpLink>, Vec<SocketAddr>) {
  let cnt = link_li.len();
  if cnt == 0 || stun_li.is_empty() {
    return (link_li, Vec::new());
  }
  let stun_rc = Rc::new(stun_li);
  let out = Rc::new(RefCell::new(Vec::with_capacity(cnt)));
  let done = Rc::new(RefCell::new(0usize));
  let notify = Rc::new(Notify::new());

  for (idx, link) in link_li.into_iter().enumerate() {
    let stun_c = Rc::clone(&stun_rc);
    let out_c = Rc::clone(&out);
    let done_c = Rc::clone(&done);
    let wake_c = Rc::clone(&notify);
    spawn_local(async move {
      let mapped = reflect_udp_socket(link.sock(), &stun_c, wait).await.ok();
      out_c.borrow_mut().push((idx, link, mapped));
      *done_c.borrow_mut() += 1;
      wake_c.notify_one();
    })
    .detach();
  }

  while *done.borrow() < cnt {
    notify.notified().await;
  }

  let mut item_li: Vec<(usize, QioUdpLink, Option<SocketAddr>)> =
    out.borrow_mut().drain(..).collect();
  item_li.sort_by_key(|(idx, ..)| *idx);
  let mut restored = Vec::with_capacity(cnt);
  let mut mapped_li = Vec::new();
  for (_, link, mapped) in item_li {
    restored.push(link);
    if let Some(sa) = mapped
      && sa.port() != 0
    {
      mapped_li.push(sa);
    }
  }
  (restored, mapped_li)
}

/// Obtains a fast public IP + NAT posture snapshot (reusing global cache if already populated).
pub async fn fast_pubip_snapshot() -> PubIpSnapshot {
  if let Some(snap) = current_pubip()
    && (snap.v4.is_some() || snap.v6.is_some())
    && (snap.nat_v4 != NatType::Unknown || snap.nat_v6 != NatType::Unknown)
  {
    return snap;
  }
  let fast_cfg = PubIpCfg {
    probe_timeout: Duration::from_millis(450),
    enable_doh: false,
    enable_dht: false,
    enable_mirror_cold_start: false,
    enable_nat_classify: true,
    raced_cfg: HedgedCfg {
      total_timeout: Duration::from_millis(400),
      attempt_timeout: Duration::from_millis(300),
      ..HedgedCfg::default()
    },
    ..PubIpCfg::default()
  };
  PubIpService::new(fast_cfg).probe_once().await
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
pub fn build_loopback_profile(link_li: &[QioUdpLink], nonce: u64) -> Option<PunchProfile> {
  if link_li.is_empty() {
    return None;
  }
  let mut cand_li = Vec::with_capacity(link_li.len());
  for link in link_li {
    push_cand(&mut cand_li, *link.local(), 100, false);
  }
  Some(PunchProfile::new(NatType::FullCone, 0, nonce, cand_li))
}

#[must_use]
pub fn build_private_v4_profile_ports(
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
    push_ip_ports(&mut cand_li, IpAddr::V4(ip), port_li, 110, false);
  }
  for &ip in lan_v4_li {
    push_ip_ports(&mut cand_li, IpAddr::V4(ip), port_li, 90, false);
  }
  if let Some(IpAddr::V4(h4)) = hint_ip
    && !is_public_ipv4(h4)
    && !h4.is_loopback()
  {
    push_ip_ports(&mut cand_li, IpAddr::V4(h4), port_li, 100, false);
  }
  if cand_li.is_empty() {
    None
  } else {
    Some(PunchProfile::new(NatType::FullCone, 0, nonce, cand_li))
  }
}

#[must_use]
pub fn build_private_v6_profile_ports(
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
    push_ip_ports(&mut cand_li, IpAddr::V6(ip), port_li, 115, false);
  }
  if let Some(IpAddr::V6(h6)) = hint_ip
    && !is_public_ipv6(h6)
    && !h6.is_loopback()
  {
    push_ip_ports(&mut cand_li, IpAddr::V6(h6), port_li, 100, false);
  }
  if cand_li.is_empty() {
    None
  } else {
    Some(PunchProfile::new(NatType::FullCone, 0, nonce, cand_li))
  }
}

struct DualPortSpec<'a> {
  v4_port_li: &'a [u16],
  v6_port_li: &'a [u16],
  priv_v4_port_li: &'a [u16],
  priv_v6_port_li: &'a [u16],
  stun_v4_mapped: &'a [SocketAddr],
  stun_v6_mapped: &'a [SocketAddr],
  snap: &'a PubIpSnapshot,
  local_net: &'a LocalNetInfo,
  hint_ip: Option<IpAddr>,
  nonce: u64,
}

fn build_dual_profile_from_ports(spec: &DualPortSpec<'_>) -> DualStackProfile {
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
      push_ip_ports(&mut cand_li, IpAddr::V4(pub4), v4_port_li, 110, true);
    }
    for &pub4 in &local_net.public_v4_li {
      push_ip_ports(&mut cand_li, IpAddr::V4(pub4), v4_port_li, 100, false);
    }
    if let Some(IpAddr::V4(h4)) = hint_ip
      && is_public_ipv4(h4)
    {
      push_ip_ports(&mut cand_li, IpAddr::V4(h4), v4_port_li, 60, false);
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
      push_ip_ports(&mut cand_li, IpAddr::V6(pub6), v6_port_li, 125, true);
    }
    for &pub6 in &local_net.public_v6_li {
      push_ip_ports(&mut cand_li, IpAddr::V6(pub6), v6_port_li, 120, false);
    }
    if let Some(IpAddr::V6(h6)) = hint_ip
      && is_public_ipv6(h6)
    {
      push_ip_ports(&mut cand_li, IpAddr::V6(h6), v6_port_li, 60, false);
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

  let private_v4 = build_private_v4_profile_ports(
    priv_v4_port_li,
    &local_net.overlay_v4_li,
    &local_net.lan_v4_li,
    hint_ip,
    nonce,
  );
  let private_v6 =
    build_private_v6_profile_ports(priv_v6_port_li, &local_net.overlay_v6_li, hint_ip, nonce);

  DualStackProfile {
    v4: v4_prof,
    v6: v6_prof,
    private_v4,
    private_v6,
  }
}

/// Discovers public/private UDP candidates across all four lanes concurrently.
pub async fn prepare_dual_stack_punch(
  mut pool: BoundUdpPool,
  nonce: u64,
  peer_ip_hint: Option<IpAddr>,
) -> PreparedDualPunch {
  if peer_ip_hint.is_some_and(|ip| ip.is_loopback()) {
    let local_prof = DualStackProfile {
      v4: build_loopback_profile(&pool.pub_v4_li, nonce),
      v6: build_loopback_profile(&pool.pub_v6_li, nonce),
      private_v4: None,
      private_v6: None,
    };
    return PreparedDualPunch {
      local_prof,
      pub_v4_li: pool.pub_v4_li,
      pub_v6_li: pool.pub_v6_li,
      priv_v4_li: pool.priv_v4_li,
      priv_v6_li: pool.priv_v6_li,
    };
  }

  let snap_slot = Rc::new(RefCell::new(None));
  let v4_slot = Rc::new(RefCell::new(None));
  let v6_slot = Rc::new(RefCell::new(None));
  // Scan interfaces first: the v6 STUN lane only helps a host that actually has
  // a public/ULA address, and a private peer hint means no reflection is needed.
  let local_net = scan_local_iface_li();
  let has_v6 = !local_net.public_v6_li.is_empty() || !local_net.overlay_v6_li.is_empty();
  let lan_peer = peer_ip_hint.is_some_and(|ip| !ip.is_loopback() && !is_public_ip(ip));
  let want_pub = !lan_peer;
  let remaining = Rc::new(RefCell::new(if want_pub {
    if has_v6 { 3u8 } else { 2u8 }
  } else {
    0
  }));
  let notify = Rc::new(Notify::new());

  if want_pub {
    let slot = Rc::clone(&snap_slot);
    let rem = Rc::clone(&remaining);
    let wake = Rc::clone(&notify);
    spawn_local(async move {
      let s = fast_pubip_snapshot().await;
      *slot.borrow_mut() = Some(s);
      *rem.borrow_mut() -= 1;
      wake.notify_one();
    })
    .detach();
  }
  if want_pub {
    let slot = Rc::clone(&v4_slot);
    let rem = Rc::clone(&remaining);
    let wake = Rc::clone(&notify);
    let pub_v4_li = mem::take(&mut pool.pub_v4_li);
    let stun4: Vec<SocketAddr> = BUILTIN_STUN_V4_LI.iter().map(|s| s.addr).take(4).collect();
    spawn_local(async move {
      let res = reflect_pool_stun(pub_v4_li, stun4, Duration::from_millis(450)).await;
      *slot.borrow_mut() = Some(res);
      *rem.borrow_mut() -= 1;
      wake.notify_one();
    })
    .detach();
  }
  if want_pub && has_v6 {
    let slot = Rc::clone(&v6_slot);
    let rem = Rc::clone(&remaining);
    let wake = Rc::clone(&notify);
    let pub_v6_li = mem::take(&mut pool.pub_v6_li);
    let stun6: Vec<SocketAddr> = BUILTIN_STUN_V6_LI.iter().map(|s| s.addr).take(4).collect();
    spawn_local(async move {
      let res = reflect_pool_stun(pub_v6_li, stun6, Duration::from_millis(450)).await;
      *slot.borrow_mut() = Some(res);
      *rem.borrow_mut() -= 1;
      wake.notify_one();
    })
    .detach();
  }

  while *remaining.borrow() > 0 {
    notify.notified().await;
  }

  let snap = snap_slot.borrow_mut().take().unwrap_or_default();
  let (pub_v4_li, stun_v4_mapped) = v4_slot
    .borrow_mut()
    .take()
    .unwrap_or_else(|| (mem::take(&mut pool.pub_v4_li), Vec::new()));
  let (pub_v6_li, stun_v6_mapped) = v6_slot
    .borrow_mut()
    .take()
    .unwrap_or_else(|| (mem::take(&mut pool.pub_v6_li), Vec::new()));
  let hint_ip = peer_ip_hint.and_then(discover_local_ip);

  let local_prof = build_dual_profile_from_ports(&DualPortSpec {
    v4_port_li: &local_port_li(&pub_v4_li),
    v6_port_li: &local_port_li(&pub_v6_li),
    priv_v4_port_li: &local_port_li(&pool.priv_v4_li),
    priv_v6_port_li: &local_port_li(&pool.priv_v6_li),
    stun_v4_mapped: &stun_v4_mapped,
    stun_v6_mapped: &stun_v6_mapped,
    snap: &snap,
    local_net: &local_net,
    hint_ip,
    nonce,
  });

  PreparedDualPunch {
    local_prof,
    pub_v4_li,
    pub_v6_li,
    priv_v4_li: mem::take(&mut pool.priv_v4_li),
    priv_v6_li: mem::take(&mut pool.priv_v6_li),
  }
}
