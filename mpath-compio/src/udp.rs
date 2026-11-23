use std::net::{SocketAddr, UdpSocket as StdUdp};
#[cfg(unix)]
use std::os::fd::AsRawFd;
#[cfg(target_os = "linux")]
use std::sync::{
  Arc,
  atomic::{AtomicBool, Ordering},
};

use compio::{buf::BufResult, net::UdpSocket};
use mpath_core::{Error, Result};
use mpath_link::{
  AsyncLink, Error as LinkError, LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta,
  Result as LinkResult,
};
#[cfg(target_os = "linux")]
use mpath_link_udp::sys::linux::{
  probe_gso, try_recv_mmsg_raw, try_send_gso_vectored_raw, try_send_mmsg_raw,
};
use mpath_link_udp::sys::{try_recv_from_raw, try_send_to_raw, tune_socket};
use socket2::{Domain, Protocol, SockAddr, Socket as Socket2, Type};

use super::slab::SlabPage;

/// Default MTU hint advertised for unbound/loopback UDP sockets.
const UDP_MTU_HINT: u16 = 1472;
/// Max GSO segments packed per send on Linux.
#[cfg(target_os = "linux")]
const GSO_MAX_SEG: u16 = 64;
/// Best-effort `SO_SNDBUF` target (4 MiB, clamped by the OS).
pub const SNDBUF_TARGET: usize = 4 << 20;
/// Best-effort `SO_RCVBUF` target (8 MiB, clamped by the OS).
pub const RCVBUF_TARGET: usize = 8 << 20;

/// One tuned UDP socket wrapped for the compio reactor.
#[derive(Clone)]
pub struct CompioUdpLink {
  sock: UdpSocket,
  meta: LinkMeta,
  #[cfg(target_os = "linux")]
  gso_on: Arc<AtomicBool>,
}

impl CompioUdpLink {
  fn from_socket2(sock2: Socket2, id: LinkId) -> Result<Self> {
    #[cfg(target_os = "linux")]
    let gso_ok = probe_gso(sock2.as_raw_fd());
    #[cfg(not(target_os = "linux"))]
    let gso_ok = false;
    let std_sock = StdUdp::from(sock2);
    let local = std_sock.local_addr()?;
    let sock = UdpSocket::from_std(std_sock)?;
    let local_link = LinkAddr::from_socket_addr(local);
    let caps = if gso_ok {
      LinkCaps::GSO
    } else {
      LinkCaps::NONE
    };
    #[cfg(target_os = "linux")]
    let gso_max_seg = if gso_ok { GSO_MAX_SEG } else { 1 };
    #[cfg(not(target_os = "linux"))]
    let gso_max_seg = 1;
    let meta = LinkMeta {
      id,
      kind: local_link.kind,
      caps,
      mtu: UDP_MTU_HINT,
      gso_max_seg,
      local: local_link,
    };
    Ok(Self {
      sock,
      meta,
      #[cfg(target_os = "linux")]
      gso_on: Arc::new(AtomicBool::new(gso_ok)),
    })
  }

  /// Binds one tuned socket with explicit [`LinkId`] (must run inside a compio runtime).
  pub fn bind_with_id(addr: SocketAddr, id: LinkId) -> Result<Self> {
    let is_v6 = addr.is_ipv6();
    let domain = if is_v6 { Domain::IPV6 } else { Domain::IPV4 };
    let sock2 = Socket2::new(domain, Type::DGRAM, Some(Protocol::UDP))?;
    tune_socket(
      &sock2,
      is_v6,
      false,
      SNDBUF_TARGET,
      RCVBUF_TARGET,
      false,
      true,
    )?;
    sock2.bind(&SockAddr::from(addr))?;
    Self::from_socket2(sock2, id)
  }

  /// Binds one tuned socket (must run inside a compio runtime).
  pub fn bind(addr: SocketAddr) -> Result<Self> {
    Self::bind_with_id(addr, LinkId(0))
  }

  /// Binds `cnt` sockets on `addr` with sequential ports starting at
  /// `addr.port()` (port 0 stays ephemeral per socket).
  pub fn bind_pool(addr: SocketAddr, cnt: usize) -> Result<Vec<Self>> {
    let mut li = Vec::with_capacity(cnt);
    for offset in 0..cnt {
      let mut next = addr;
      if addr.port() != 0 {
        let delta = u16::try_from(offset).map_err(|_| Error::Link(LinkError::Addr))?;
        let port = addr
          .port()
          .checked_add(delta)
          .ok_or(Error::Link(LinkError::Addr))?;
        next.set_port(port);
      }
      let id = LinkId(u32::try_from(offset).unwrap_or(u32::MAX));
      li.push(Self::bind_with_id(next, id)?);
    }
    Ok(li)
  }

  /// Bound local address.
  #[must_use]
  pub const fn local(&self) -> &LinkAddr {
    &self.meta.local
  }

  /// Kind of the wrapped socket.
  #[must_use]
  pub const fn kind(&self) -> LinkKind {
    self.meta.kind
  }

  /// Wraps an already-bound `std::net::UdpSocket` (e.g. handed off from hole punching)
  /// into a `CompioUdpLink` without reopening its file descriptor.
  pub fn from_std_with_id(std_sock: StdUdp, id: LinkId) -> Result<Self> {
    let is_v6 = std_sock.local_addr()?.is_ipv6();
    let sock2 = Socket2::from(std_sock);
    tune_socket(
      &sock2,
      is_v6,
      false,
      SNDBUF_TARGET,
      RCVBUF_TARGET,
      false,
      true,
    )?;
    Self::from_socket2(sock2, id)
  }
}

impl AsyncLink<SlabPage> for CompioUdpLink {
  fn meta(&self) -> &LinkMeta {
    &self.meta
  }

  async fn send_to(&self, dst: &LinkAddr, buf: SlabPage) -> (LinkResult<usize>, SlabPage) {
    let Ok(sa) = dst.to_socket_addr() else {
      return (Err(LinkError::Addr), buf);
    };
    let BufResult(sent, buf) = self.sock.send_to(buf, sa).await;
    (sent.map_err(LinkError::Io), buf)
  }

  async fn recv_from(&self, mut buf: SlabPage) -> (LinkResult<(usize, LinkAddr)>, SlabPage) {
    buf.clear();
    let BufResult(res, buf) = self.sock.recv_from(buf).await;
    let out = res
      .map(|(len, src)| (len, LinkAddr::from_socket_addr(src)))
      .map_err(LinkError::Io);
    (out, buf)
  }

  #[cfg(unix)]
  fn try_send_to(&self, dst: &LinkAddr, buf: &[u8]) -> Option<LinkResult<usize>> {
    try_send_to_raw(self.sock.as_raw_fd(), dst, buf)
  }

  #[cfg(unix)]
  fn try_recv_from(&self, buf: &mut [u8]) -> Option<LinkResult<(usize, LinkAddr)>> {
    try_recv_from_raw(self.sock.as_raw_fd(), buf)
  }

  #[cfg(target_os = "linux")]
  fn try_send_gso_vectored(
    &self,
    dst: &LinkAddr,
    seg_li: &[&[u8]],
    seg_len: u16,
  ) -> Option<LinkResult<usize>> {
    try_send_gso_vectored_raw(self.sock.as_raw_fd(), dst, seg_li, seg_len, &self.gso_on)
  }

  #[cfg(target_os = "linux")]
  fn try_send_mmsg(&self, dst: &LinkAddr, pkt_li: &[&[u8]]) -> Option<LinkResult<usize>> {
    try_send_mmsg_raw(self.sock.as_raw_fd(), dst, pkt_li)
  }

  #[cfg(target_os = "linux")]
  fn try_recv_mmsg(
    &self,
    buf_li: &mut [&mut [u8]],
    out_li: &mut [(usize, LinkAddr)],
  ) -> Option<LinkResult<usize>> {
    try_recv_mmsg_raw(self.sock.as_raw_fd(), buf_li, out_li)
  }

  #[cfg(target_os = "linux")]
  fn gso_enabled(&self) -> bool {
    self.gso_on.load(Ordering::Relaxed)
  }
}
