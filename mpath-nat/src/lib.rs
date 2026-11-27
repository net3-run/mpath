#![cfg_attr(docsrs, feature(doc_cfg))]

//! Sans-I/O NAT detection, RFC 5389 STUN binary codec, and 9-state NAT
//! classification.

mod classify;
mod error;
mod nat_type;
mod stun;

pub use classify::{NatClassifier, NatProbeInput, NatReport};
pub use error::{Error, Result};
pub use nat_type::NatType;
pub use stun::{StunReq, StunResp};
