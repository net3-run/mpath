#![cfg_attr(docsrs, feature(doc_cfg))]

//! Runtime-agnostic NAT hole-punching coordination layer and Cone/Sym/TCP strategies.

mod cone;
mod coord;
mod error;
mod host;
mod packet;
mod policy;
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
pub use error::{Error, Result};
pub use host::{CtlPunchSignal, Either, PunchHost, PunchSignal, select2};
pub use packet::{PUNCH_MAGIC, PUNCH_PKT_LEN, PunchPacket, PunchProbeKind};
pub use policy::{PunchMethod, UdpNatClass, select_punch_method};
pub use probe::{UdpProbeCfg, probe_udp_links};
pub use profile::{Candidate, MAX_CANDIDATE_CNT, MSG_PUNCH_PROFILE, PunchProfile};
pub use sym::{MSG_SYM_ACK, MSG_SYM_SYN, SymPuncher};
pub use tcp::{MSG_TCP_GO, MSG_TCP_SYN, TcpPuncher};
