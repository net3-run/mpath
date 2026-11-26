//! Loopback helpers shared by the udp integration tests.

use std::{
  net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6},
  thread,
  time::{Duration, Instant},
};

use mpath_link::{DatagramLink, LinkAddr, LinkRecvMeta, RxSlot};
use mpath_link_udp::{UdpConfig, UdpLink};

/// Single-datagram payload cap, mirroring `MTU_HINT_DEFAULT`.
pub const MTU: usize = 1472;

/// Deadline for loopback delivery: macOS netisr defers loopback UDP, so a
/// recv racing the send syscall may legitimately see an empty queue.
const WAIT: Duration = Duration::from_secs(2);

/// `127.0.0.1:port` as a v4 [`LinkAddr`].
pub fn dst4(port: u16) -> LinkAddr {
  let sa = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port));
  LinkAddr::from_socket_addr(sa)
}

/// `[::1]:port` as a v6 [`LinkAddr`].
pub fn dst6(port: u16) -> LinkAddr {
  let sa = SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::LOCALHOST, port, 0, 0));
  LinkAddr::from_socket_addr(sa)
}

/// Pool config binding the given explicit ports with default tuning.
pub fn bind_cfg(port_li: &[u16]) -> UdpConfig {
  UdpConfig {
    port_li: port_li.to_vec(),
    ..UdpConfig::default()
  }
}

/// Polls `try_recv` until a datagram lands or [`WAIT`] elapses.
pub fn wait_recv(link: &mut UdpLink, buf: &mut [u8]) -> Option<(usize, LinkAddr, LinkRecvMeta)> {
  let deadline = Instant::now() + WAIT;
  loop {
    match link.try_recv(buf) {
      Ok(Some(hit)) => return Some(hit),
      Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(1)),
      _ => return None,
    }
  }
}

/// Polls `try_recv_batch` until `expect` slots fill or [`WAIT`] elapses;
/// loopback delivery is async, so a partial batch may arrive across calls.
pub fn wait_recv_batch(link: &mut UdpLink, out: &mut [RxSlot<'_>], expect: usize) -> usize {
  let deadline = Instant::now() + WAIT;
  let mut got = 0;
  while got < expect && Instant::now() < deadline {
    match link.try_recv_batch(&mut out[got..]) {
      Ok(0) => thread::sleep(Duration::from_millis(1)),
      Ok(cnt) => got += cnt,
      Err(_) => break,
    }
  }
  got
}
