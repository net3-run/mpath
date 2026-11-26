#![cfg_attr(docsrs, feature(doc_cfg))]

//! High-throughput multi-port UDP datagram pool implementing
//! `mpath-link`.
//!
//! [`MultiUdpPool`] opens 1..=64 parallel local ports to bypass ECMP hash
//! pinning and kernel UDP lock contention, drives platform batch syscalls
//! (`sendmmsg`/`recvmmsg` on Linux, `sendmsg`/`recvmsg` elsewhere) and
//! probes `UDP_SEGMENT` GSO with automatic latch-off fallback. [`UdpLink`]
//! wraps it behind the runtime-free [`mpath_link::DatagramLink`] trait.

mod config;
mod error;
mod link;
mod pool;
pub mod sys;

pub use config::{
  BUF_SIZE_DEFAULT, BUF_SIZE_MAX, BUF_SIZE_MIN, GSO_MAX_SEG, MTU_HINT_DEFAULT, PORT_CNT_MAX,
  UdpConfig,
};
pub use error::{Error, Result};
pub use link::UdpLink;
pub use pool::MultiUdpPool;
