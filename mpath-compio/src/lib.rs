#![cfg_attr(docsrs, feature(doc_cfg))]

//! Completion-style async driver over `compio` reusing the sans-I/O
//! [`mpath_core::MpSession`] core: one reactor thread owns
//! `Rc<RefCell<MpSession>>`, N RX tasks feed an inbox, and cross-core users
//! talk through a bounded [`MpShardHandle`] (`crossfire`).

mod conn;
mod driver;
mod punch;
mod shard;
mod slab;
mod udp;

pub use conn::{CompioMpConn, CompioMpListener};
pub use punch::{CompioLink, CompioPunchHost};
pub use shard::MpShardHandle;
pub use slab::{LocalSlabPool, SLAB_CAP, SlabPage};
pub use udp::{CompioUdpLink, RCVBUF_TARGET, SNDBUF_TARGET};
