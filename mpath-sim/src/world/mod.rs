//! Deterministic discrete-event network world simulation.

mod control;
mod flow;
mod host;
mod inner;
mod link;
mod node;
mod socket;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

pub use control::SimControlPair;
pub use flow::{PairOutput, SimFlow, drive_flow_li, drive_session_pair, run_pair};
pub use host::SimPunchHost;
pub use inner::{SimPacketTrace, SimWorld};
pub use link::{SimLink, SimPage};
use mpath_link::{LinkAddr, LinkKind};

const MTU_UDP: u16 = 1472;
const MTU_TCP: u16 = 1460;
const STUN_ADDR_V4: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)), 3478);

const fn v4_link_addr(kind: LinkKind, ip: Ipv4Addr, port: u16) -> LinkAddr {
  let sa = SocketAddr::new(IpAddr::V4(ip), port);
  match kind {
    LinkKind::UdpV4 => LinkAddr::from_socket_addr(sa),
    LinkKind::TcpV4 => LinkAddr::from_tcp_addr(sa),
    _ => {
      let mut addr = LinkAddr::from_socket_addr(sa);
      addr.kind = kind;
      addr
    }
  }
}
