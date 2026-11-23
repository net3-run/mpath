#![cfg_attr(docsrs, feature(doc_cfg))]

//! Deterministic discrete-event network, stateless ISP policer, 9-state NAT
//! simulator, and PCAP writer for offline verification (`publish = false`).

mod clock;
mod error;
mod nat;
mod pcap;
mod profile;
mod world;

pub use clock::SimClock;
pub use error::{Error, Result};
pub use nat::SimNat;
pub use pcap::PcapWriter;
pub use profile::{LinkProfile, SimLinkStat};
pub use world::{
  SimControlPair, SimLink, SimPage, SimPunchHost, SimWorld, drive_sessions, run_pair,
};
