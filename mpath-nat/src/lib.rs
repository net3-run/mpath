#![cfg_attr(docsrs, feature(doc_cfg))]

//! Sans-I/O NAT detection, RFC 5389 STUN binary codec, and 9-state NAT
//! classification.

mod classify;
mod error;
mod hedge;
mod nat_type;
mod portmap;
mod stun;

pub use classify::{NatClassifier, NatProbeInput, NatReport};
pub use error::{Error, Result};
pub use hedge::{EwmaRtt, adaptive_hedge_delay};
pub use nat_type::NatType;
pub use portmap::{
  MapLease, MapProtocol, MapRequest, NATPMP_RENEW_SEC, NATPMP_VERSION, PCP_LIFETIME_SEC,
  PCP_OP_MAP, PCP_SUCCESS, PCP_VERSION, PcpMapResponse, decode_natpmp_map, decode_pcp_map,
  renew_after_sec,
};
pub use stun::{StunReq, StunResp};
