#![cfg_attr(docsrs, feature(doc_cfg))]

//! Zero-encryption `ihash` packet obfuscation and O(1) session demultiplexing for `mpath`.

mod error;
mod key;
mod link;

pub use error::{Error, Result};
pub use key::{OBFS_HDR_LEN, ObfsKey};
pub use link::ObfsLink;
