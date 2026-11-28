//! Deterministic discrete-event network, stateless ISP policer, 9-state NAT
//! simulator, PCAP writer, and multiplexed `ChannelData` relay (`publish = false`).

mod clock;
mod error;
mod nat;
mod pcap;
mod profile;
pub mod relay;
mod world;

pub use clock::SimClock;
pub use error::{Error, Result};
pub use nat::SimNat;
pub use pcap::PcapWriter;
pub use profile::{LinkProfile, SimLinkStat};
pub use relay::{
  CHANNEL_HDR_LEN, ChannelDataHdr, PushOutcome, RelayError, RelayLink, RelayQueue, RelayResult,
};
pub use world::{
  SimControlPair, SimFlow, SimLink, SimPacketTrace, SimPage, SimPunchHost, SimWorld, drive_flow_li,
  drive_sessions, run_pair,
};
