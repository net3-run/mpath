#![cfg_attr(docsrs, feature(doc_cfg))]

//! Dual-stack 4-lane NAT traversal, STUN reflection, TCP simultaneous open,
//! and zero-encryption obfuscated hole-punch bootstrap helpers over `qio`.

mod error;
mod obfs_boot;
mod pool;
mod punch;

pub use error::{Error, Result};
pub use obfs_boot::{
  boot_bbb_client, boot_bbb_client_with_prep, daemon_spray_obfs_punch, probe_obfs_udp,
};
pub use pool::{
  BoundUdpPool, OVERLAY_INITIAL_MTU, PreparedDualPunch, SharedBootPool, bind_multi_lane_udp_pool,
  bind_pool_best_effort, build_loopback_profile, build_private_v4_profile_ports,
  build_private_v6_profile_ports, discover_local_ip, fast_pubip_snapshot, inject_hint_into_profile,
  local_port_li, prepare_dual_stack_punch, push_cand, push_ip_ports, reflect_pool_stun,
};
pub use punch::{
  CLIENT_GLARE_NONCE, DualPunchRace, MSG_CARRIER_READY, MSG_TCP_PUNCH_REQ, SERVER_GLARE_NONCE,
  accept_server_tcp, client_tcp_punch, dial_server_tcp, race_dual_stack_udp, recv_ctl_kind,
  run_dual_udp_negotiation, server_tcp_punch,
};
