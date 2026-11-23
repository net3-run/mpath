#![cfg_attr(docsrs, feature(doc_cfg))]

//! Path-local congestion control abstractions and shared core state without
//! I/O, dynamic dispatch or allocation.
//!
//! Individual strategy crates implement [`CcAlgorithm`] atop [`CoreState`] and
//! compose statically via `mpath-cc-mix`.

mod config;
mod core_state;
mod decision;
mod error;
mod filter;
mod mode;
mod num;
mod sample;
mod snapshot;
mod state;
mod time;
mod trait_cc;

pub use config::{CongestionConfig, DEFAULT_BURST_BYTE_MAX, HighspeedTuning, MSS_BYTE};
pub use core_state::CoreState;
pub use decision::SendDecision;
pub use error::{Error, Result};
pub use filter::WindowedMax;
pub use mode::CongestionMode;
pub use num::{byte_per_sec, mul_div};
pub use sample::{AckSample, LossSample};
pub use snapshot::CongestionSnapshot;
pub use state::CongestionState;
pub use time::{deadline, micro, mul_dur};
pub use trait_cc::CcAlgorithm;
