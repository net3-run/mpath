#![cfg_attr(docsrs, feature(doc_cfg))]

//! Sans-I/O NAT detection, RFC 5389 STUN binary codec, 9-state NAT
//! classification, and UPnP IGD / NAT-PMP lease state machine.

mod classify;
mod error;
mod nat_type;
mod port_map;
mod stun;

pub use classify::{NatClassifier, NatProbeInput, NatReport};
pub use error::{Error, Result};
pub use nat_type::NatType;
pub use port_map::{
  NatPmpExtAddrResp, NatPmpMapReq, NatPmpMapResp, PortMapLease, PortMapProto,
  encode_natpmp_ext_addr_req, encode_upnp_add_port_mapping, parse_upnp_ext_ip,
};
pub use stun::{StunReq, StunResp};
