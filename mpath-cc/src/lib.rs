#![cfg_attr(docsrs, feature(doc_cfg))]

//! Path-local congestion control algorithms and shared core state without
//! I/O, dynamic dispatch, atomics, or allocation.

mod algo;
mod config;
mod core_state;
mod decision;
mod delivery_rate;
mod error;
mod filter;
mod mode;
mod num;
mod sample;
mod snapshot;
mod state;
mod time;

pub use algo::{Congestion, SwitchEvent};
pub use config::{CongestionConfig, DEFAULT_BURST_BYTE_MAX, HighspeedTuning, MSS_BYTE};
pub use core_state::CoreState;
pub use decision::SendDecision;
pub use delivery_rate::{DeliveryRateEstimator, PktRateState, RateSample};
pub use error::{Error, Result};
pub use filter::{MinMax, MinMaxSample, WindowedMax};
pub use mode::CongestionMode;
pub use num::{byte_per_sec, mul_div, mul_div_ns, mul_div_ppm};
pub use sample::{AckSample, LossSample};
pub use snapshot::CongestionSnapshot;
pub use state::CongestionState;
pub use time::{deadline, micro, mul_dur};
