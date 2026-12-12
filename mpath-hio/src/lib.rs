#![cfg_attr(docsrs, feature(doc_cfg))]

//! Completion-style async driver over `hio` reusing the sans-I/O
//! [`mpath_core::MpSession`] core: one reactor thread owns
//! `Rc<RefCell<MpSession>>`, N RX tasks feed an inbox, and cross-core users
//! talk through a bounded [`MpShardHandle`] (`hio::chan`).

mod bytes_buf;
mod conn;
mod driver;
mod handle;
mod mux;
mod pump;
mod punch;
mod session_drive;
mod shard;
mod slab;
mod tcp;
mod udp;

pub use conn::{HioMpConn, HioMpListener, HioMpPathAdder, HioMpTelemetry};
pub use handle::MpSessionHandle;
#[doc(hidden)]
pub use mux::MuxTimerWheel;
pub use mux::{
  HioMpMux, MuxSessionHandle, dial_mux_tcp, mux_driver_cfg, mux_runtime_builder, tcp_rx_cap,
};
pub use punch::{HioLink, HioPunchHost, ObfsPunchHost};
pub use shard::MpShardHandle;
pub use slab::{LocalSlabPool, SLAB_CAP, SlabPage};
pub use tcp::{TcpError, TcpLink, TcpListener, TcpResult};
pub use udp::{HioUdpLink, RCVBUF_TARGET, SNDBUF_TARGET};
