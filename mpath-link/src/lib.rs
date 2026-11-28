#![cfg_attr(docsrs, feature(doc_cfg))]

//! Runtime-free link abstractions, address model, and async zero-copy traits for `mpath`.

mod addr;
mod async_link;
mod error;

pub use addr::{
  ADDR_WIRE_LEN, ECN_CE, ECN_ECT0, ECN_ECT1, ECN_NOT_ECT, LinkAddr, LinkCaps, LinkId, LinkKind,
  LinkMeta, RxMeta,
};
pub use async_link::{AsyncLink, OwnedBuf};
pub use error::{Error, LinkError, Result};
