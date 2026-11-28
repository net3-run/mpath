#![cfg_attr(docsrs, feature(doc_cfg))]

//! Sans-I/O NAT detection, RFC 5389 STUN binary codec, and 9-state NAT
//! classification.

mod classify;
mod error;
mod nat_type;
mod portmap;
mod stun;

pub use classify::{NatClassifier, NatProbeInput, NatReport};
pub use error::{Error, Result};
pub use nat_type::NatType;
pub use portmap::{
  MapLease, MapProtocol, MapRequest, NATPMP_RENEW_SEC, NATPMP_VERSION, PCP_LIFETIME_SEC,
  PCP_OP_MAP, PCP_SUCCESS, PCP_VERSION, PcpMapResponse, decode_natpmp_map, decode_natpmp_public,
  decode_pcp_map, mapping_useful, pcp_retryable, renew_after_sec,
};
pub use stun::{StunReq, StunResp};
