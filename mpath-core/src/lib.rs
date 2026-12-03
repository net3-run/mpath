#![cfg_attr(docsrs, feature(doc_cfg))]

//! Standalone sans-I/O multipath multi-carrier ARQ transport with per-stream
//! congestion control.
//!
//! Layering:
//! - [`wire`]: compact big-endian codecs for the 11-byte packet header and the
//!   combinable frame set (`Hello`/`Data`/`Ack`/...).
//! - [`MpSession`]: the whole protocol as a sans-I/O state machine driven by
//!   caller-supplied `Instant` values. No sockets, no clocks, no threads.
//!
//! The default dependency surface keeps strictly to `bytes`, `fearless_simd`,
//! `getrandom`, `ihash`, `mpath-cc`, `mpath-codec`, `mpath-link` and `thiserror`.

mod class;
mod config;
mod delay;
mod error;
pub mod fec;
mod path;
mod stats;
mod stream;

pub mod wire;

pub use class::StreamClass;
pub use config::{
  MTU_BASE, MTU_HARD_MAX, MTU_MAX, MTU_MAX_V4, MTU_MAX_V6, MTU_MIN, MpConfig, WND_MAX,
};
pub use delay::PathDelaySensor;
pub use error::{Error, Result};
pub use path::PathState;
pub use stats::{PathStat, SessionStats};
pub use stream::Chunk;

mod session;

pub use session::{FlightDebug, MpSession, RetiredPath, Role, SessionState, TxSink};
