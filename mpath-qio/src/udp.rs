#[cfg(unix)]
use std::os::fd::AsRawFd;
use std::{
  cell::Cell,
  io::{self, ErrorKind},
  net::{Ipv4Addr, SocketAddr, UdpSocket as StdUdp},
};

use ihash::{HashSet, HashSetExt};
use mpath_core::{Error, Result};
use mpath_link::{
  AsyncLink, Error as LinkError, LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta,
  Result as LinkResult,
};
use qio::{
  net::{NetCore, SockOpt, current_net_core},
  udp::{BATCH_CAP, UdpPktMeta, UdpSock},
};

use super::slab::SlabPage;

/// Default MTU hint advertised for unbound/loopback UDP sockets.
const UDP_MTU_HINT: u16 = 1472;
/// Max GSO segments packed per send; mirrors the `LinkMeta` contract.
const GSO_MAX_SEG: u16 = 64;
/// Best-effort `SO_SNDBUF` target (4 MiB, clamped by the OS).
pub const SNDBUF_TARGET: usize = 4 << 20;
/// Best-effort `SO_RCVBUF` target (8 MiB, clamped by the OS).
pub const RCVBUF_TARGET: usize = 8 << 20;

/// One tuned UDP socket wrapped for the `qio` reactor.
pub struct QioUdpLink {
  sock: UdpSock,
  meta: LinkMeta,
  /// GSO was probed once at construction and latched off after a hard failure.
  gso_ok: Cell<bool>,
}

impl QioUdpLink {
  /// Wraps a bound socket, probing GSO availability exactly once.
  fn from_sock(sock: UdpSock, id: LinkId) -> Result<Self> {
    let local = sock.local_addr().map_err(io::Error::from)?;
    let local_link = LinkAddr::from_socket_addr(local);
    let gso_ok = sock.gso_max_seg() > 1;
    // `qio` exposes `set_gro`, but kernel coalescing folds several datagrams
    // into one buffer while `AsyncLink` publishes only `(len, src)` and drops
    // `UdpPktMeta::gso_seg`; the RX path could neither split nor size the
    // aggregate, so GRO must stay off until the link surface carries segment
    // metadata (or the driver migrates to `UdpRecvBatch`).
    let mut caps = LinkCaps::NONE;
    if cfg!(unix) {
      // `recvmmsg` / `sendmmsg` back the `try_recv_mmsg` / `try_send_mmsg` paths.
      caps |= LinkCaps::BATCH_SEND | LinkCaps::BATCH_RECV;
    }
    if local.is_ipv6() {
      caps |= LinkCaps::IPV6;
    }
    // A successful TOS write proves this socket can carry ECN marking.
    if sock.set_tos_ecn(0).is_ok() {
      caps |= LinkCaps::ECN;
    }
    if gso_ok {
      caps |= LinkCaps::GSO;
    }
    let meta = LinkMeta {
      id,
      kind: local_link.kind,
      caps,
      mtu: UDP_MTU_HINT,
      gso_max_seg: if gso_ok { GSO_MAX_SEG } else { 1 },
      local: local_link,
    };
    Ok(Self {
      sock,
      meta,
      gso_ok: Cell::new(gso_ok),
    })
  }

  /// Overrides the advertised path MTU (for example a conservative `1200`
  /// for overlay/Tailscale pools); a zero `mtu` keeps the detected hint.
  #[must_use]
  pub fn with_mtu(mut self, mtu: u16) -> Self {
    if mtu > 0 {
      self.meta.mtu = mtu;
    }
    self
  }

  /// Binds one tuned socket with explicit [`LinkId`] (must run inside a `qio` runtime).
  pub fn bind_with_id(addr: SocketAddr, id: LinkId) -> Result<Self> {
    let core = current_net_core();
    let sock = bind_one(&core, addr)?;
    Self::from_sock(sock, id)
  }

  /// Binds one tuned socket (must run inside a `qio` runtime).
  pub fn bind(addr: SocketAddr) -> Result<Self> {
    Self::bind_with_id(addr, LinkId(0))
  }

  /// Binds `cnt` sockets on `addr` with sequential ports starting at
  /// `addr.port()`; port 0 binds independent OS-assigned random sockets
  /// deduplicating ports across the pool.
  pub fn bind_pool(addr: SocketAddr, cnt: usize) -> Result<Vec<Self>> {
    let mut li = Vec::with_capacity(cnt);
    if cnt == 0 {
      return Ok(li);
    }
    let core = current_net_core();
    if addr.port() == 0 {
      let mut seen = HashSet::with_capacity(cnt);
      let mut dup_li = Vec::new();
      while li.len() < cnt {
        let sock = bind_one(&core, addr)?;
        let port = sock.local_addr().map_err(io::Error::from)?.port();
        if !seen.insert(port) {
          dup_li.push(sock);
          // Guard against pathological kernel port wrap on tiny ephemeral ranges.
          if dup_li.len() >= 16 {
            return Err(Error::Link(LinkError::Addr));
          }
          continue;
        }
        let id = LinkId(u32::try_from(li.len()).unwrap_or(u32::MAX));
        li.push(Self::from_sock(sock, id)?);
      }
      return Ok(li);
    }
    // An explicit base port keeps the contiguous-pool contract of `qio`.
    let sock_li = bind_pool_at(&core, addr, cnt)?;
    for (offset, sock) in sock_li.into_iter().enumerate() {
      let id = LinkId(u32::try_from(offset).unwrap_or(u32::MAX));
      li.push(Self::from_sock(sock, id)?);
    }
    Ok(li)
  }

  /// Binds one tuned socket at each exact `SocketAddr` in `addr_li`, keeping
  /// the exact OS-assigned ports fixed across restarts or multi-session loops.
  pub fn bind_addr_li(addr_li: &[SocketAddr]) -> Result<Vec<Self>> {
    let mut li = Vec::with_capacity(addr_li.len());
    if addr_li.is_empty() {
      return Ok(li);
    }
    let core = current_net_core();
    for (offset, &addr) in addr_li.iter().enumerate() {
      let id = LinkId(u32::try_from(offset).unwrap_or(u32::MAX));
      let sock = bind_one(&core, addr)?;
      li.push(Self::from_sock(sock, id)?);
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

  /// Underlying `qio` UDP socket handle (e.g. for pre-handoff STUN reflection).
  #[must_use]
  pub const fn sock(&self) -> &UdpSock {
    &self.sock
  }

  /// Wraps an already-bound `std::net::UdpSocket` (e.g. handed off from hole
  /// punching) into a [`QioUdpLink`] without reopening its file descriptor.
  pub fn from_std_with_id(std_sock: StdUdp, id: LinkId) -> Result<Self> {
    tune_std_udp(&std_sock);
    let sock = UdpSock::from_std(current_net_core(), std_sock).map_err(io::Error::from)?;
    Self::from_sock(sock, id)
  }
}

/// Applies best-effort buffer sizing and PMTUD don't-fragment options to an
/// already-opened standard UDP socket adopted from hole punching.
#[cfg(unix)]
fn tune_std_udp(sock: &StdUdp) {
  let fd = sock.as_raw_fd();
  let set_i32 = |level: libc::c_int, name: libc::c_int, val: libc::c_int| {
    // SAFETY: `fd` is an open socket owned by `sock`, and `&val` points to a
    // valid stack `c_int` for the duration of `setsockopt`.
    unsafe {
      libc::setsockopt(
        fd,
        level,
        name,
        (&raw const val).cast::<libc::c_void>(),
        size_of::<libc::c_int>() as libc::socklen_t,
      );
    }
  };
  let snd = i32::try_from(SNDBUF_TARGET).unwrap_or(i32::MAX);
  let rcv = i32::try_from(RCVBUF_TARGET).unwrap_or(i32::MAX);
  set_i32(libc::SOL_SOCKET, libc::SO_SNDBUF, snd);
  set_i32(libc::SOL_SOCKET, libc::SO_RCVBUF, rcv);
  #[cfg(any(target_os = "linux", target_os = "macos"))]
  let is_v6 = sock.local_addr().is_ok_and(|sa| sa.is_ipv6());
  #[cfg(target_os = "linux")]
  {
    set_i32(
      libc::IPPROTO_IP,
      libc::IP_MTU_DISCOVER,
      libc::IP_PMTUDISC_PROBE,
    );
    if is_v6 {
      set_i32(
        libc::IPPROTO_IPV6,
        libc::IPV6_MTU_DISCOVER,
        libc::IPV6_PMTUDISC_PROBE,
      );
    }
  }
  #[cfg(target_os = "macos")]
  {
    set_i32(libc::IPPROTO_IP, libc::IP_DONTFRAG, 1);
    if is_v6 {
      set_i32(libc::IPPROTO_IPV6, libc::IPV6_DONTFRAG, 1);
    }
  }
}

#[cfg(not(unix))]
fn tune_std_udp(_sock: &StdUdp) {}

/// True when `bind_with_cfg` failed because the OS rejected large socket
/// buffers or an optional tuning flag (not address-in-use or permission errors).
fn is_opt_reject(err: &qio::IoError) -> bool {
  let io_err = io::Error::from(*err);
  if matches!(
    io_err.kind(),
    ErrorKind::InvalidInput | ErrorKind::Unsupported
  ) {
    return true;
  }
  #[cfg(unix)]
  if let Some(code) = io_err.raw_os_error() {
    return code == libc::ENOBUFS
      || code == libc::ENOMEM
      || code == libc::EINVAL
      || code == libc::ENOPROTOOPT;
  }
  false
}

/// Builds the fully tuned options applied to every bound socket.
fn tuned_opt() -> SockOpt {
  SockOpt::new()
    .with_reuse_addr(true)
    .with_dont_frag(true)
    .with_snd_buf(SNDBUF_TARGET)
    .with_rcv_buf(RCVBUF_TARGET)
}

/// Builds the OS-default fallback used when large buffers exhaust kernel memory.
fn plain_opt() -> SockOpt {
  SockOpt::new().with_reuse_addr(true).with_dont_frag(true)
}

/// Binds one socket, retreating to OS-default buffers when tuning is rejected.
fn bind_one(core: &NetCore, addr: SocketAddr) -> Result<UdpSock> {
  match UdpSock::bind_with_cfg(core.clone(), addr, &tuned_opt()) {
    Ok(sock) => Ok(sock),
    // macOS can report `ENOBUFS`/`EINVAL` for an oversized `SO_SNDBUF`, so a
    // second attempt with operating-system defaults keeps the link usable.
    Err(ref err) if is_opt_reject(err) => UdpSock::bind_with_cfg(core.clone(), addr, &plain_opt())
      .map_err(io::Error::from)
      .map_err(Error::from),
    Err(err) => Err(Error::from(io::Error::from(err))),
  }
}

/// Binds a contiguous port run, retreating to OS-default buffers as a whole.
fn bind_pool_at(core: &NetCore, addr: SocketAddr, cnt: usize) -> Result<Vec<UdpSock>> {
  match UdpSock::bind_pool_with_cfg(core.clone(), addr, cnt, &tuned_opt()) {
    Ok(sock_li) => Ok(sock_li),
    Err(ref err) if is_opt_reject(err) => {
      UdpSock::bind_pool_with_cfg(core.clone(), addr, cnt, &plain_opt())
        .map_err(io::Error::from)
        .map_err(Error::from)
    }
    Err(err) => Err(Error::from(io::Error::from(err))),
  }
}

/// Maps a `qio` I/O failure onto the link error surface.
fn link_io(err: qio::IoError) -> LinkError {
  LinkError::Io(err.into())
}

impl AsyncLink<SlabPage> for QioUdpLink {
  fn meta(&self) -> &LinkMeta {
    &self.meta
  }

  async fn send_to(&self, dst: &LinkAddr, buf: SlabPage) -> (LinkResult<usize>, SlabPage) {
    let Ok(sa) = dst.to_socket_addr() else {
      return (Err(LinkError::Addr), buf);
    };
    let (sent, buf) = self.sock.send_to(buf, sa).await;
    (sent.map_err(link_io), buf)
  }

  async fn recv_from(&self, mut buf: SlabPage) -> (LinkResult<(usize, LinkAddr)>, SlabPage) {
    buf.clear();
    let (res, buf) = self.sock.recv_from(buf).await;
    let out = res
      .map(|(len, src)| (len, LinkAddr::from_socket_addr(src)))
      .map_err(link_io);
    (out, buf)
  }

  fn try_send_to(&self, dst: &LinkAddr, buf: &[u8]) -> Option<LinkResult<usize>> {
    let Ok(sa) = dst.to_socket_addr() else {
      return Some(Err(LinkError::Addr));
    };
    self
      .sock
      .try_send_to(buf, sa)
      .map(|res| res.map_err(link_io))
  }

  fn try_recv_from(&self, buf: &mut [u8]) -> Option<LinkResult<(usize, LinkAddr)>> {
    self.sock.try_recv_from(buf).map(|res| {
      res
        .map(|(len, src)| (len, LinkAddr::from_socket_addr(src)))
        .map_err(link_io)
    })
  }

  fn try_send_gso_vectored(
    &self,
    dst: &LinkAddr,
    seg_li: &[&[u8]],
    seg_len: u16,
  ) -> Option<LinkResult<usize>> {
    if !self.gso_ok.get() {
      return None;
    }
    let Ok(sa) = dst.to_socket_addr() else {
      return Some(Err(LinkError::Addr));
    };
    match self.sock.try_send_gso_vec(seg_li, sa, seg_len) {
      Some(Err(err)) => {
        let err = io::Error::from(err);
        // A backend that rejects the offload never accepts it later, so one
        // hard failure latches the fast path off for the rest of the link.
        let reject = err.raw_os_error().is_some_and(|code| {
          #[cfg(unix)]
          {
            code == libc::EIO
              || code == libc::EINVAL
              || code == libc::ENOPROTOOPT
              || code == libc::EOPNOTSUPP
          }
          #[cfg(not(unix))]
          {
            let _ = code;
            true
          }
        });
        if reject {
          self.gso_ok.set(false);
        }
        Some(Err(LinkError::Io(err)))
      }
      Some(Ok(sent)) => Some(Ok(sent)),
      None => None,
    }
  }

  fn try_send_mmsg(&self, dst: &LinkAddr, pkt_li: &[&[u8]]) -> Option<LinkResult<usize>> {
    let Ok(sa) = dst.to_socket_addr() else {
      return Some(Err(LinkError::Addr));
    };
    // One destination broadcasts to every packet in the batch.
    let addr_li = [sa];
    self
      .sock
      .try_send_slice_batch(pkt_li, &addr_li)
      .map(|res| res.map_err(link_io))
  }

  fn try_recv_mmsg(
    &self,
    buf_li: &mut [&mut [u8]],
    out_li: &mut [(usize, LinkAddr)],
  ) -> Option<LinkResult<usize>> {
    let cnt = buf_li.len().min(out_li.len()).min(BATCH_CAP);
    if cnt == 0 {
      return Some(Ok(0));
    }
    let placeholder = UdpPktMeta {
      addr: SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)),
      len: 0,
      gso_seg: 0,
      ecn: 0,
    };
    let mut recv_into = |meta_li: &mut [UdpPktMeta]| {
      match self
        .sock
        .try_recv_slice_batch(&mut buf_li[..cnt], &mut meta_li[..cnt])
      {
        Some(Ok(n)) => {
          for (slot, meta) in out_li.iter_mut().zip(meta_li.iter()).take(n) {
            *slot = (meta.len, LinkAddr::from_socket_addr(meta.addr));
          }
          Some(Ok(n))
        }
        Some(Err(err)) => Some(Err(link_io(err))),
        // `qio` reports an empty socket as `None`, while the `AsyncLink`
        // contract reserves `None` for an unsupported carrier and uses `Ok(0)`
        // for `WouldBlock`, so the two must be translated here.
        None => Some(Ok(0)),
      }
    };
    if cnt <= 16 {
      let mut meta_li = [placeholder; 16];
      recv_into(&mut meta_li)
    } else {
      let mut meta_li = [placeholder; BATCH_CAP];
      recv_into(&mut meta_li)
    }
  }

  fn gso_enabled(&self) -> bool {
    self.gso_ok.get()
  }
}
