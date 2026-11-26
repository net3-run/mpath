#![cfg_attr(docsrs, feature(doc_cfg))]

//! Decoupled control-plane bootstrap and messaging abstractions.
//!
//! Overlay or relay providers (Yggdrasil, Mycelium, Veilid, TCP/WebSocket
//! relays) implement [`ControlBootstrap`] and [`ControlChannel`], passing
//! [`ControlMsg`] envelopes without knowing NAT, punching, or data-plane types.

mod channel;
mod endpoint;
mod error;
mod msg;

pub use channel::{ControlBootstrap, ControlChannel};
pub use endpoint::{EndpointKind, MAX_ENDPOINT_LEN, PeerEndpoint};
pub use error::{Error, Result};
pub use msg::{
  ControlMsg, MAX_MSG_PAYLOAD, NS_CUSTOM, NS_PUNCH, NS_PUNCH_CONE, NS_PUNCH_SYM, NS_PUNCH_TCP,
  NS_SESSION, decode_payload, encode_payload, encode_payload_vec,
};
