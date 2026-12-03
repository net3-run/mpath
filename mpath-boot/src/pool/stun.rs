use std::{net::SocketAddr, rc::Rc, time::Duration};

use hio::{JoinHandle, spawn_local};
use mpath_hio::HioUdpLink;
use mpath_nat::NatType;
use mpath_pubip::{
  HedgedCfg, PubIpCfg, PubIpService, PubIpSnapshot, current as current_pubip, reflect_udp_socket,
};

struct CancelHandleLiOnDrop<T>(Vec<JoinHandle<T>>);

impl<T> Drop for CancelHandleLiOnDrop<T> {
  fn drop(&mut self) {
    for h in self.0.drain(..) {
      h.cancel();
    }
  }
}

/// Reflects all sockets in `link_li` concurrently against public STUN responders.
pub async fn reflect_pool_stun(
  link_li: Vec<HioUdpLink>,
  stun_li: Vec<SocketAddr>,
  wait: Duration,
) -> (Vec<HioUdpLink>, Vec<SocketAddr>) {
  let cnt = link_li.len();
  if cnt == 0 || stun_li.is_empty() {
    return (link_li, Vec::new());
  }
  let stun_rc = Rc::new(stun_li);
  let mut handle_li = CancelHandleLiOnDrop(Vec::with_capacity(cnt));
  for link in link_li {
    let stun_c = Rc::clone(&stun_rc);
    handle_li.0.push(spawn_local(async move {
      let mapped = reflect_udp_socket(link.sock(), &stun_c, wait).await.ok();
      (link, mapped)
    }));
  }

  let mut restored = Vec::with_capacity(cnt);
  let mut mapped_li = Vec::new();
  // Drain from index 0 so dropping mid-flight cancels any unawaited handles.
  while !handle_li.0.is_empty() {
    let handle = handle_li.0.remove(0);
    if let Ok((link, mapped)) = handle.await {
      restored.push(link);
      if let Some(sa) = mapped
        && sa.port() != 0
      {
        mapped_li.push(sa);
      }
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
