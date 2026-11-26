use std::{
  io,
  net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6},
  os::fd::{AsRawFd, RawFd},
};

use libc::c_int;
use mpath_link::{LinkAddr, LinkKind, LinkRecvMeta, RxSlot};
use socket2::{Domain, Protocol, SockAddr, Socket, Type};

use crate::{
  config::UdpConfig,
  error::{Error, Result},
  sys,
};

/// One pool socket with family facts fixed at bind time.
struct Sock {
  io: Socket,
  /// IPv6 socket (covers dual-mode).
  v6: bool,
  /// IPv4-mapped traffic accepted, i.e. `IPV6_V6ONLY` off.
  dual: bool,
}

impl Sock {
  fn fd(&self) -> RawFd {
    self.io.as_raw_fd()
  }

  /// Destination sockaddr for this socket: dual-mode maps v4 targets into
  /// `::ffff:a.b.c.d` so one socket serves both families.
  fn dst_sa(&self, dst: &LinkAddr) -> Result<SockAddr> {
    let sa = dst.to_socket_addr().map_err(|_| Error::Addr)?;
    Ok(match sa {
      SocketAddr::V4(v4) if self.dual => {
        SockAddr::from(SocketAddrV6::new(v4.ip().to_ipv6_mapped(), v4.port(), 0, 0))
      }
      sa => SockAddr::from(sa),
    })
  }
}

/// Address family side of a socket, driving best-effort DF/ECN options.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fam {
  V4,
  V6Only,
  V6Dual,
}

fn tune(io: &Socket, cfg: &UdpConfig, fam: Fam) -> Result<(usize, usize)> {
  let target = cfg.buf_size_effective();
  sys::tune_socket(
    io,
    fam != Fam::V4,
    fam == Fam::V6Dual,
    target,
    target,
    cfg.ecn,
    false,
  )?;
  Ok((
    io.send_buffer_size().unwrap_or(target),
    io.recv_buffer_size().unwrap_or(target),
  ))
}

fn open_v4(port: u16, cfg: &UdpConfig) -> Result<Sock> {
  let io = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
  tune(&io, cfg, Fam::V4)?;
  io.bind(&SockAddr::from(SocketAddrV4::new(
    Ipv4Addr::UNSPECIFIED,
    port,
  )))?;
  Ok(Sock {
    io,
    v6: false,
    dual: false,
  })
}

fn open_v6(port: u16, dual: bool, cfg: &UdpConfig) -> Result<Sock> {
  let io = Socket::new(Domain::IPV6, Type::DGRAM, Some(Protocol::UDP))?;
  io.set_only_v6(!dual)?;
  tune(&io, cfg, if dual { Fam::V6Dual } else { Fam::V6Only })?;
  io.bind(&SockAddr::from(SocketAddrV6::new(
    Ipv6Addr::UNSPECIFIED,
    port,
    0,
    0,
  )))?;
  Ok(Sock { io, v6: true, dual })
}

/// N parallel local UDP sockets (1..=64 ports) sharing one dispatch cursor.
///
/// Spreading flows over distinct local ports bypasses ECMP five-tuple hash
/// pinning and single-core kernel UDP lock contention. All I/O is
/// non-blocking; a full queue surfaces as `WouldBlock`.
pub struct MultiUdpPool {
  sock_li: Vec<Sock>,
  rr: usize,
  gso_on: bool,
  closed: bool,
  buf_snd: usize,
  buf_rcv: usize,
  mtu: u16,
}

impl MultiUdpPool {
  /// Binds `kind` sockets on the configured port set. `UdpDual` prefers one
  /// dual-mode IPv6 socket per port and falls back to a v4+v6 pair (then to
  /// v4-only) when the platform lacks dual-stack or IPv6 support.
  pub fn bind(cfg: &UdpConfig, kind: LinkKind) -> Result<Self> {
    if !kind.is_udp() {
      return Err(Error::Kind);
    }
    let port_li = cfg.port_resolved()?;
    let mut sock_li: Vec<Sock> = Vec::with_capacity(port_li.len());
    for port in port_li {
      let opened = match kind {
        LinkKind::UdpV4 => open_v4(port, cfg).map(|s| vec![s]),
        LinkKind::UdpV6 => open_v6(port, false, cfg).map(|s| vec![s]),
        _ => match open_v6(port, true, cfg) {
          Ok(s) => Ok(vec![s]),
          Err(_) => {
            // Dual-mode or IPv6 unavailable: degrade v4+v6 pair, then v4.
            let v4 = open_v4(port, cfg);
            let v6 = open_v6(port, false, cfg);
            match (v4, v6) {
              (Ok(a), Ok(b)) => Ok(vec![a, b]),
              (Ok(a), Err(_)) | (Err(_), Ok(a)) => Ok(vec![a]),
              (Err(e), Err(_)) => Err(e),
            }
          }
        },
      };
      let mut one = opened?;
      sock_li.append(&mut one);
    }
    let gso_on = cfg.enable_gso && sys::imp::probe_gso(sock_li[0].fd());
    let first = &sock_li[0];
    let (buf_snd, buf_rcv) = (
      first.io.send_buffer_size().unwrap_or(0),
      first.io.recv_buffer_size().unwrap_or(0),
    );
    Ok(Self {
      sock_li,
      rr: 0,
      gso_on,
      closed: false,
      buf_snd,
      buf_rcv,
      mtu: cfg.mtu_effective(),
    })
  }

  /// Local port count actually bound.
  #[must_use]
  pub fn port_cnt(&self) -> usize {
    self.sock_li.len()
  }

  /// Pollable fds, one per local port.
  pub fn fd_li(&self) -> impl Iterator<Item = RawFd> + Clone {
    self.sock_li.iter().map(Sock::fd)
  }

  /// Effective `(SO_SNDBUF, SO_RCVBUF)` of the first socket.
  #[must_use]
  pub fn buf_size(&self) -> (usize, usize) {
    (self.buf_snd, self.buf_rcv)
  }

  /// Whether kernel `UDP_SEGMENT` GSO sends are active.
  #[must_use]
  pub fn gso_on(&self) -> bool {
    self.gso_on
  }

  /// Effective mtu hint served through [`mpath_link::LinkMeta`].
  #[must_use]
  pub fn mtu(&self) -> u16 {
    self.mtu
  }

  /// Bound address of the first socket; `None` after [`Self::close`].
  #[must_use]
  pub fn local(&self) -> Option<SocketAddr> {
    self.sock_li.first()?.io.local_addr().ok()?.as_socket()
  }

  #[must_use]
  pub fn closed(&self) -> bool {
    self.closed
  }

  /// Releases all sockets; subsequent I/O fails with [`Error::Closed`].
  pub fn close(&mut self) {
    self.closed = true;
    self.sock_li.clear();
  }

  /// Round-robin socket selection returning the raw fd and the
  /// socket-specific destination address.
  fn pick(&mut self, dst: &LinkAddr) -> Result<(RawFd, SockAddr)> {
    let n = self.sock_li.len();
    let idx = self.rr % n;
    self.rr = self.rr.wrapping_add(1);
    let sock = &self.sock_li[idx];
    let sa = sock.dst_sa(dst)?;
    Ok((sock.fd(), sa))
  }

  pub(crate) fn send(&mut self, dst: &LinkAddr, pkt: &[u8]) -> Result<usize> {
    if self.closed {
      return Err(Error::Closed);
    }
    let (fd, sa) = self.pick(dst)?;
    sys::imp::send_batch(fd, &sa, &[pkt])?;
    Ok(pkt.len())
  }

  pub(crate) fn send_batch(&mut self, dst: &LinkAddr, pkt_li: &[&[u8]]) -> Result<usize> {
    if self.closed {
      return Err(Error::Closed);
    }
    let mut sent = 0;
    let mut rest = pkt_li;
    while !rest.is_empty() {
      let (fd, sa) = self.pick(dst)?;
      let take = rest.len().min(sys::BATCH_MAX);
      match sys::imp::send_batch(fd, &sa, rest) {
        Ok(n) => {
          sent += n;
          if n < take {
            break;
          }
          rest = &rest[take..];
        }
        Err(err) if err.kind() == io::ErrorKind::WouldBlock && sent > 0 => break,
        Err(err) => return Err(Error::Io(err)),
      }
    }
    Ok(sent)
  }

  pub(crate) fn send_gso(&mut self, dst: &LinkAddr, buf: &[u8], seg_len: u16) -> Result<usize> {
    if self.closed {
      return Err(Error::Closed);
    }
    let (fd, sa) = self.pick(dst)?;
    let seg_cnt = sys::imp::send_gso(fd, &sa, buf, seg_len, &mut self.gso_on)?;
    Ok(seg_cnt)
  }

  pub(crate) fn recv(&mut self, buf: &mut [u8]) -> Result<Option<(usize, LinkAddr, LinkRecvMeta)>> {
    if self.closed {
      return Err(Error::Closed);
    }
    let n = self.sock_li.len();
    for i in 0..n {
      let idx = (self.rr + i) % n;
      let fd = self.sock_li[idx].fd();
      let mut slot_li = [RxSlot::new(&mut *buf)];
      match sys::imp::recv_batch(fd, &mut slot_li) {
        Ok(1) => {
          self.rr = (idx + 1) % n;
          let slot = &slot_li[0];
          let meta = slot.meta;
          return Ok(Some((meta.len, slot.src, meta)));
        }
        Ok(_) => {}
        Err(err) if err.kind() == io::ErrorKind::WouldBlock => {}
        Err(err) => return Err(Error::Io(err)),
      }
    }
    Ok(None)
  }

  pub(crate) fn recv_batch(&mut self, out: &mut [RxSlot<'_>]) -> Result<usize> {
    if self.closed {
      return Err(Error::Closed);
    }
    let n = self.sock_li.len();
    let mut total = 0;
    let mut tried = 0;
    let mut idx = self.rr % n;
    while total < out.len() && tried < n {
      let fd = self.sock_li[idx].fd();
      match sys::imp::recv_batch(fd, &mut out[total..]) {
        Ok(0) => {
          idx = (idx + 1) % n;
          tried += 1;
        }
        Ok(cnt) => total += cnt,
        Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
          idx = (idx + 1) % n;
          tried += 1;
        }
        Err(err) => return Err(Error::Io(err)),
      }
    }
    self.rr = idx;
    Ok(total)
  }

  pub(crate) fn set_tos_ecn(&mut self, dscp_ecn: u8) -> Result<()> {
    if self.closed {
      return Err(Error::Closed);
    }
    let val = c_int::from(dscp_ecn);
    for sock in &self.sock_li {
      let fd = sock.fd();
      if sock.v6 {
        sys::set_opt(fd, libc::IPPROTO_IPV6, libc::IPV6_TCLASS, val)?;
      } else {
        sys::set_opt(fd, libc::IPPROTO_IP, libc::IP_TOS, val)?;
      }
      if sock.dual {
        // Best-effort: some kernels reject IP-level options on v6 sockets.
        sys::set_opt_soft(fd, libc::IPPROTO_IP, libc::IP_TOS, val);
      }
    }
    Ok(())
  }
}
