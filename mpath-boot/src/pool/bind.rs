use std::{
  mem,
  net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
  time::Duration,
};

use hio::spawn_local;
use mpath_hio::HioUdpLink;
use mpath_link::is_public_ip;
use mpath_pubip::{BUILTIN_STUN_V4_LI, BUILTIN_STUN_V6_LI, scan_local_iface_li};
use mpath_punch::DualStackProfile;

use super::{
  BoundUdpPool, OVERLAY_INITIAL_MTU, PreparedDualPunch,
  cand::{build_loopback_profile, discover_local_ip, local_port_li},
  profile::{DualPortSpec, build_dual_profile},
  stun::{fast_pubip_snapshot, reflect_pool_stun},
};
use crate::{CancelOnDrop, Result};

/// Best-effort bind of `cnt` UDP sockets on `ip` with optional MTU override.
#[must_use]
pub fn bind_pool_best_effort(ip: IpAddr, cnt: usize, mtu_hint: u16) -> Vec<HioUdpLink> {
  if cnt == 0 {
    return Vec::new();
  }
  let li = HioUdpLink::bind_pool(SocketAddr::new(ip, 0), cnt).unwrap_or_default();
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
    let pool = HioUdpLink::bind_pool(SocketAddr::new(ip, 0), port_cnt)?;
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

  // Scan interfaces first: the v6 STUN lane only helps a host that actually has
  // a public/ULA address, and a private peer hint means no reflection is needed.
  let local_net = scan_local_iface_li();
  let has_v6 = !local_net.public_v6_li.is_empty() || !local_net.overlay_v6_li.is_empty();
  let lan_peer = peer_ip_hint.is_some_and(|ip| !ip.is_loopback() && !is_public_ip(ip));
  let want_pub = !lan_peer;

  let (snap, (pub_v4_li, stun_v4_mapped), (pub_v6_li, stun_v6_mapped)) = if want_pub {
    let mut snap_task = CancelOnDrop(Some(spawn_local(fast_pubip_snapshot())));
    let stun4: Vec<SocketAddr> = BUILTIN_STUN_V4_LI.iter().map(|s| s.addr).take(4).collect();
    let mut v4_task = CancelOnDrop(Some(spawn_local(reflect_pool_stun(
      mem::take(&mut pool.pub_v4_li),
      stun4,
      Duration::from_millis(450),
    ))));
    let mut v6_task = if has_v6 {
      let stun6: Vec<SocketAddr> = BUILTIN_STUN_V6_LI.iter().map(|s| s.addr).take(4).collect();
      Some(CancelOnDrop(Some(spawn_local(reflect_pool_stun(
        mem::take(&mut pool.pub_v6_li),
        stun6,
        Duration::from_millis(450),
      )))))
    } else {
      None
    };

    let snap = snap_task.join().await.unwrap_or_default();
    let v4_res = v4_task.join().await.unwrap_or_default();
    let v6_res = match v6_task.as_mut() {
      Some(task) => task.join().await.unwrap_or_default(),
      None => (mem::take(&mut pool.pub_v6_li), Vec::new()),
    };
    (snap, v4_res, v6_res)
  } else {
    (
      Default::default(),
      (mem::take(&mut pool.pub_v4_li), Vec::new()),
      (mem::take(&mut pool.pub_v6_li), Vec::new()),
    )
  };
  let hint_ip = peer_ip_hint.and_then(discover_local_ip);

  let local_prof = build_dual_profile(&DualPortSpec {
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
