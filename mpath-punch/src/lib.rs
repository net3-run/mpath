#![cfg_attr(docsrs, feature(doc_cfg))]

//! Runtime-agnostic NAT hole-punching coordination layer.
//!
//! Defines the NAT decision policy, 32-byte [`PunchPacket`] verification probe,
//! control signaling adapter [`PunchSignal`], async zero-copy [`PunchHost`],
//! symmetric [`PunchStrategy`] (`initiate` / `respond`), and
//! [`PunchCoordinator`] with simultaneous-open glare resolution, backoff,
//! blacklisting, single-flight symmetric scan lock, and zero-fd path handoff.

mod coord;
mod error;
mod host;
mod packet;
mod policy;
mod probe;
mod profile;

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
pub use profile::{
  Candidate, MAX_CANDIDATE_CNT, MSG_PUNCH_FALLBACK_RELAY, MSG_PUNCH_GLARE_ACK, MSG_PUNCH_PROFILE,
  PunchProfile,
};
