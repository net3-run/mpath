#![cfg_attr(docsrs, feature(doc_cfg))]

//! Cross-platform multipath weak-network terminal and command runner (`uuh`).

pub mod cli;
pub mod client;
pub mod daemon;
mod error;
pub mod exec;
pub mod ipc;
pub mod proto;
pub mod pty;
pub mod serve_session;
pub mod tty;

pub use error::{Error, Result};
