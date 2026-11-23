#![cfg_attr(docsrs, feature(doc_cfg))]

//! Runtime-agnostic 4-byte `ChannelData` multiplexed relay carrier and
//! bounded drop-oldest forwarding queue.
//!
//! Wraps any [`mpath_link::AsyncLink<B>`] without depending on `compio` or
//! `tokio`, enabling identical relay execution in both production reactors
//! (`mpath-compio`) and discrete simulation (`mpath-sim-net`).

mod channel_data;
mod error;
mod queue;
mod relay_link;

pub use channel_data::{CHANNEL_HDR_LEN, ChannelDataHdr};
pub use error::{Error, Result};
pub use queue::{PushOutcome, RelayQueue};
pub use relay_link::RelayLink;
