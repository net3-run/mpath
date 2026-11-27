#![cfg_attr(docsrs, feature(doc_cfg))]

//! Runtime-agnostic NAT hole-punching coordination layer and Cone/Sym/TCP strategies.

mod cone;
mod coord;
mod dual;
mod error;
mod host;
mod packet;
mod policy;
mod port;
mod probe;
mod profile;
mod sym;
mod tcp;

pub use cone::{ConePuncher, MSG_CONE_ACK, MSG_CONE_SYN};
pub use coord::{
  GlareRole, PunchBackoff, PunchBlacklist, PunchContext, PunchCoordinator, PunchStrategy,
  PunchedPath, SymPunchGuard, SymPunchLock, push_unique_addr, recv_ctl_decode, resolve_glare,
  send_ctl_encode,
};
pub use dual::{
  DualFamily, DualStackProfile, MSG_DUAL_PROFILE, NoopSignal, PunchLane, build_family_dst_li,
  exchange_dual_profile,
};
pub use error::{Error, Result};
pub use host::{CtlPunchSignal, Either, PunchHost, PunchSignal, select2};
pub use packet::{PUNCH_MAGIC, PUNCH_PKT_LEN, PunchPacket, PunchProbeKind};
pub use policy::{PunchMethod, UdpNatClass, select_punch_method};
pub use probe::{UdpProbeCfg, probe_udp_links, same_ip_family};
pub use profile::{Candidate, MAX_CANDIDATE_CNT, MSG_PUNCH_PROFILE, PunchProfile};
pub use sym::{
  BOTH_EASY_SYM_SOCKET_CNT, DST_PORT_OFFSET, MSG_SYM_ACK, MSG_SYM_SYN, PortSpray, SPRAY_PORT_CNT,
  SYM_SOCKET_CNT, SymPuncher,
};
pub use tcp::{MSG_TCP_GO, MSG_TCP_SYN, TcpPuncher};
