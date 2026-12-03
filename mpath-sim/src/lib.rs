//! Deterministic discrete-event network, stateless ISP policer, 9-state NAT
//! simulator, PCAP writer, and multiplexed `ChannelData` relay (`publish = false`).

use std::{
  net::{IpAddr, Ipv4Addr},
  time::Duration,
};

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
  PairOutput, SimControlPair, SimFlow, SimLink, SimPacketTrace, SimPage, SimPunchHost, SimWorld,
  drive_flow_li, drive_session_pair, run_pair,
};

/// Converts `dur` to whole microseconds, saturating to `u64::MAX`.
pub(crate) const fn dur_to_us(dur: Duration) -> u64 {
  let us = dur.as_micros();
  if us > u64::MAX as u128 {
    u64::MAX
  } else {
    us as u64
  }
}

/// Extracts the IPv4 address or returns `0.0.0.0` for non-IPv4 placeholders.
pub(crate) const fn ipv4_or_unspec(ip: IpAddr) -> Ipv4Addr {
  match ip {
    IpAddr::V4(v4) => v4,
    IpAddr::V6(_) => Ipv4Addr::UNSPECIFIED,
  }
}
