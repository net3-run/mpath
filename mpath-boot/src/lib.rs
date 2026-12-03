#![cfg_attr(docsrs, feature(doc_cfg))]

//! Reusable dual-stack 4-lane NAT traversal, STUN reflection, TCP simultaneous
//! open, and multipath bootstrap facade over `hio` (`mpath-hio`, `mpath-punch`).

use std::time::{Duration, Instant};

use hio::JoinHandle;

mod carrier;
mod error;
mod pool;
mod portmap;
mod race;
mod session;
mod tcp;

pub use carrier::{AeadCarrier, BootCarrier, ObfsCarrier, PlainCarrier};
pub use error::{Error, Result};
pub use pool::{
  BootPortSpec, BoundUdpPool, OVERLAY_INITIAL_MTU, PreparedDualPunch, SharedBootPool,
  bind_multi_lane_udp_pool, bind_pool_best_effort, discover_local_ip, extract_tcp_addr_li,
  extract_udp_addr_li, fast_pubip_snapshot, inject_hint_into_profile,
  inject_peer_hint_into_prepared, local_port_li, prepare_dual_stack_punch,
};
pub use portmap::{
  GATEWAY_PORT, GatewayLease, GatewayLeaseCfg, GatewayWire, PortMapSnapshot,
  discover_default_gateway,
};
pub use race::{
  CLIENT_GLARE_NONCE, DualPunchRace, DualUdpOutcome, MSG_CARRIER_READY, SERVER_GLARE_NONCE,
  race_dual_stack_udp, recv_ctl_kind, roam_obfs_udp, run_dual_udp_negotiation,
};
pub use session::{
  BootCfg, BootConn, BootParts, PeerBootSpec, boot_client_p2p, boot_mux_client, boot_server_p2p,
  mux_daemon_spray, run_mux_sym_server_punch,
};
pub use tcp::{
  MSG_TCP_PUNCH_REQ, PreparedTcpPunch, TcpPunchCand, dial_mux_tcp_any, obfs_tcp_sim_open,
  prepare_tcp_punch,
};

/// Computes a saturating monotonic deadline that never panics on large durations.
pub(crate) fn deadline_after(dur: Duration) -> Instant {
  let now = Instant::now();
  now
    .checked_add(dur)
    .or_else(|| now.checked_add(Duration::from_secs(86_400 * 365 * 10)))
    .unwrap_or(now)
}

/// Cancels an unawaited [`JoinHandle`] on drop so cancelled callers never leak
/// background tasks.
pub(crate) struct CancelOnDrop<T>(pub(crate) Option<JoinHandle<T>>);

impl<T> Drop for CancelOnDrop<T> {
  fn drop(&mut self) {
    self.cancel();
  }
}

impl<T> CancelOnDrop<T> {
  pub(crate) fn as_mut(&mut self) -> Option<&mut JoinHandle<T>> {
    self.0.as_mut()
  }

  pub(crate) fn take(&mut self) -> Option<JoinHandle<T>> {
    self.0.take()
  }

  pub(crate) fn cancel(&mut self) {
    if let Some(h) = self.0.take() {
      h.cancel();
    }
  }
}

impl<T: 'static> CancelOnDrop<T> {
  pub(crate) async fn join(&mut self) -> Option<T> {
    let res = self.0.as_mut()?.await.ok();
    self.0 = None;
    res
  }
}
