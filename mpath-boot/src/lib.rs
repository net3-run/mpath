#![cfg_attr(docsrs, feature(doc_cfg))]

//! Reusable dual-stack 4-lane NAT traversal, STUN reflection, TCP simultaneous
//! open, and multipath bootstrap facade over `qio` (`mpath-qio`, `mpath-punch`).

mod carrier;
mod error;
mod pool;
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
pub use race::{
  CLIENT_GLARE_NONCE, DualPunchRace, MSG_CARRIER_READY, SERVER_GLARE_NONCE, race_dual_stack_udp,
  recv_ctl_kind, roam_obfs_udp, run_dual_udp_negotiation,
};
pub use session::{
  BootCfg, BootConn, PeerBootSpec, boot_client_p2p, boot_mux_client, boot_server_p2p,
  mux_daemon_spray, run_mux_sym_server_punch,
};
pub use tcp::{
  MSG_TCP_PUNCH_REQ, PreparedTcpPunch, TcpPunchCand, dial_mux_tcp_any, obfs_tcp_sim_open,
  prepare_tcp_punch,
};
