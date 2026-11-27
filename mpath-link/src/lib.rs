#![cfg_attr(docsrs, feature(doc_cfg))]

//! Runtime-free link abstractions, address model, and async zero-copy traits for `mpath`.

mod addr;
mod async_link;
mod error;

pub use addr::{ADDR_WIRE_LEN, LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta, RxMeta};
pub use async_link::{AsyncLink, OwnedBuf};
pub use error::{Error, LinkError, Result};
