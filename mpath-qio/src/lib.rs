#![cfg_attr(docsrs, feature(doc_cfg))]

//! Completion-style async driver over `qio` reusing the sans-I/O
//! [`mpath_core::MpSession`] core: one reactor thread owns
//! `Rc<RefCell<MpSession>>`, N RX tasks feed an inbox, and cross-core users
//! talk through a bounded [`MpShardHandle`] (`qio::chan`).

mod conn;
mod driver;
mod mux;
mod pump;
mod punch;
mod shard;
mod slab;
mod tcp;
mod udp;

pub use conn::{QioMpConn, QioMpListener, QioMpPathAdder, QioMpTelemetry};
pub use mux::{MuxSessionHandle, QioMpMux, dial_mux_tcp, tcp_rx_cap};
pub use punch::{ObfsPunchHost, QioLink, QioPunchHost};
pub use shard::MpShardHandle;
pub use slab::{LocalSlabPool, SLAB_CAP, SlabPage};
pub use tcp::{TcpError, TcpLink, TcpListener, TcpResult};
pub use udp::{QioUdpLink, RCVBUF_TARGET, SNDBUF_TARGET};
