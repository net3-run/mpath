#![cfg_attr(docsrs, feature(doc_cfg))]

//! Runtime-free link abstractions, address model, and async zero-copy traits for `mpath`.

mod addr;
mod async_link;
mod error;

pub use addr::{
  ADDR_WIRE_LEN, ECN_CE, ECN_ECT0, ECN_ECT1, ECN_NOT_ECT, LinkAddr, LinkCaps, LinkId, LinkKind,
  LinkMeta, RxMeta, decode_opt_ip, encode_opt_ip, is_public_ip, is_public_ipv4, is_public_ipv6,
};
pub use async_link::{AsyncLink, OwnedBuf, RecvFromOutcome};
pub use error::{Error, Result};
