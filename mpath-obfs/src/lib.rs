#![cfg_attr(docsrs, feature(doc_cfg))]

//! Zero-copy `ihash` obfuscation, single-pass AES-128-GCM AEAD, anti-replay,
//! and O(1) session demultiplexing for `mpath`.

mod error;
mod key;
mod link;

pub use error::{Error, Result};
pub use key::{
  OBFS_AEAD_HDR_LEN, OBFS_HDR_LEN, ObfsKey, ObfsMode, REPLAY_WIN_BITS, ReplayTable, ReplayWindow,
  SENDER_SEQ_BITS, SENDER_SEQ_MASK,
};
pub use link::ObfsLink;
