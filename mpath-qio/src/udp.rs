use std::{
  cell::Cell,
  io::{self, ErrorKind},
  net::{Ipv4Addr, SocketAddr},
};

use bytes::BytesMut;
use mpath_core::{Error, Result};
use mpath_link::{
  AsyncLink, Error as LinkError, LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta,
  Result as LinkResult, RxMeta,
};
use qio::{
  buf::ByteBufMut,
  net::{NetCore, SockOpt, current_net_core},
  udp::{BATCH_CAP, UdpError as QioUdpError, UdpPktMeta, UdpSock},
};

use super::slab::SlabPage;

/// Default MTU hint advertised for IPv4 UDP sockets (`1500 - 20 IP - 8 UDP`).
const UDP_MTU_HINT_V4: u16 = 1472;
/// Default MTU hint advertised for IPv6 UDP sockets (`1500 - 40 IPv6 - 8 UDP`).
const UDP_MTU_HINT_V6: u16 = 1452;
/// Max GSO segments packed per send; mirrors the `LinkMeta` contract.
const GSO_MAX_SEG: u16 = 64;
/// Best-effort `SO_SNDBUF` target (4 MiB, clamped by the OS).
pub const SNDBUF_TARGET: usize = 4 << 20;
/// Best-effort `SO_RCVBUF` target (8 MiB, clamped by the OS).
pub const RCVBUF_TARGET: usize = 8 << 20;

/// Kernel UDP GSO treats the iovec list as one stream split at `seg_len`; only
/// the final segment may be short, and every datagram must be non-empty.
#[inline]
fn gso_shape_ok(seg_li: &[&[u8]], seg_len: u16) -> bool {
  let seg_len = usize::from(seg_len);
  if seg_len == 0 {
    return false;
  }
  let Some((last, head)) = seg_li.split_last() else {
    return false;
  };
  !last.is_empty() && last.len() <= seg_len && head.iter().all(|seg| seg.len() == seg_len)
}

/// One tuned UDP socket wrapped for the `qio` reactor.
pub struct QioUdpLink {
  sock: UdpSock,
  meta: LinkMeta,
  /// GSO was probed once at construction and latched off after a hard failure.
  gso_ok: Cell<bool>,
}

impl QioUdpLink {
  /// Wraps a bound socket, probing GSO and enabling Linux `UDP_GRO` when supported.
  fn from_sock(sock: UdpSock, id: LinkId) -> Result<Self> {
    let local = sock.local_addr().map_err(io::Error::from)?;
    let local_link = LinkAddr::from_socket_addr(local);
    let gso_seg = sock.gso_max_seg();
    let gso_ok = gso_seg > 1;
    #[cfg(target_os = "linux")]
    let gro_ok = sock.set_gro(true).is_ok();
    #[cfg(not(target_os = "linux"))]
    let gro_ok = false;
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
    if gro_ok {
      caps |= LinkCaps::GRO;
    }
    if !sock.dont_frag_ok() {
      caps |= LinkCaps::MAY_FRAGMENT;
    }
    let meta = LinkMeta {
      id,
      kind: local_link.kind,
      caps,
      mtu: if local.is_ipv6() {
        UDP_MTU_HINT_V6
      } else {
        UDP_MTU_HINT_V4
      },
      gso_max_seg: if gso_ok { gso_seg.min(GSO_MAX_SEG) } else { 1 },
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

  /// Binds one `SO_REUSEADDR`/`SO_REUSEPORT` UDP socket so multi-core workers
  /// can share the same local port via kernel flow steering.
  pub fn bind_reuse_port(addr: SocketAddr, id: LinkId) -> Result<Self> {
    let core = current_net_core();
    let sock = bind_one_opt(&core, addr, true)?;
    Self::from_sock(sock, id)
  }

  /// Binds one tuned socket (must run inside a `qio` runtime).
  pub fn bind(addr: SocketAddr) -> Result<Self> {
    Self::bind_with_id(addr, LinkId(0))
  }

  /// Binds `cnt` sockets on `addr` with sequential ports starting at
  /// `addr.port()`; port 0 binds independent OS-assigned ephemeral sockets.
  pub fn bind_pool(addr: SocketAddr, cnt: usize) -> Result<Vec<Self>> {
    let mut li = Vec::with_capacity(cnt);
    if cnt == 0 {
      return Ok(li);
    }
    let core = current_net_core();
    if addr.port() == 0 {
      for offset in 0..cnt {
        let sock = bind_one(&core, addr)?;
        let id = LinkId(u32::try_from(offset).unwrap_or(u32::MAX));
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

  /// Sets the IPv4 TTL or IPv6 unicast hop limit for outbound datagrams (`1..=255`).
  pub fn set_ttl(&self, ttl: u32) -> Result<()> {
    self.sock.set_ttl(ttl).map_err(io::Error::from)?;
    Ok(())
  }
}

/// True when `bind_with_cfg` failed because the OS rejected large socket
/// buffers or an optional tuning flag (not address-in-use or permission errors).
fn is_opt_reject(err: &QioUdpError) -> bool {
  // A policy rejection (pool count, port overflow, closed handle) is never
  // fixed by retrying with default buffer sizes.
  match err {
    QioUdpError::Io(err) => is_opt_reject_io(*err),
    _ => false,
  }
}

/// Same classification for an I/O failure that did not pass through [`qio::udp::UdpError`].
fn is_opt_reject_io(err: qio::IoError) -> bool {
  let io_err = io::Error::from(err);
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

fn sock_opt(reuse_port: bool) -> SockOpt {
  if reuse_port {
    SockOpt::new().with_reuse_addr_port().with_dont_frag(true)
  } else {
    // UDP has no TIME_WAIT; setting SO_REUSEADDR lets Linux assign colliding ephemeral ports.
    SockOpt::new().with_dont_frag(true)
  }
}

/// Builds the fully tuned options applied to every bound socket.
fn tuned_opt(reuse_port: bool) -> SockOpt {
  sock_opt(reuse_port)
    .with_snd_buf(SNDBUF_TARGET)
    .with_rcv_buf(RCVBUF_TARGET)
}

/// Builds the OS-default fallback used when large buffers exhaust kernel memory.
fn plain_opt(reuse_port: bool) -> SockOpt {
  sock_opt(reuse_port)
}

/// Binds one socket, retreating to OS-default buffers when tuning is rejected.
fn bind_one_opt(core: &NetCore, addr: SocketAddr, reuse_port: bool) -> Result<UdpSock> {
  match UdpSock::bind_with_cfg(core.clone(), addr, &tuned_opt(reuse_port)) {
    Ok(sock) => Ok(sock),
    // macOS can report `ENOBUFS`/`EINVAL` for an oversized `SO_SNDBUF`, so a
    // second attempt with operating-system defaults keeps the link usable.
    Err(ref err) if is_opt_reject_io(*err) => {
      UdpSock::bind_with_cfg(core.clone(), addr, &plain_opt(reuse_port))
        .map_err(io::Error::from)
        .map_err(Error::from)
    }
    Err(err) => Err(Error::from(io::Error::from(err))),
  }
}

fn bind_one(core: &NetCore, addr: SocketAddr) -> Result<UdpSock> {
  bind_one_opt(core, addr, false)
}

/// Binds a contiguous port run, retreating to OS-default buffers as a whole.
fn bind_pool_at(core: &NetCore, addr: SocketAddr, cnt: usize) -> Result<Vec<UdpSock>> {
  match UdpSock::bind_pool_with_cfg(core.clone(), addr, cnt, &tuned_opt(false)) {
    Ok(sock_li) => Ok(sock_li),
    Err(ref err) if is_opt_reject(err) => {
      UdpSock::bind_pool_with_cfg(core.clone(), addr, cnt, &plain_opt(false))
        .map_err(io::Error::from)
        .map_err(Error::from)
    }
    Err(err) => Err(Error::from(io::Error::from(err))),
  }
}

/// Maps a `qio` I/O failure onto the link error surface.
fn link_io(err: impl Into<qio::IoError>) -> LinkError {
  LinkError::Io(err.into().into())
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

  async fn recv_meta_from(&self, mut buf: SlabPage) -> (LinkResult<RxMeta>, SlabPage) {
    buf.prepare_for_rx();
    let (res, page) = self.sock.recv_meta_from(buf).await;
    let out = match res {
      Ok(meta) if meta.truncated => Err(LinkError::MsgTooLarge {
        max: meta.len,
        got: meta.len.saturating_add(1),
      }),
      Ok(meta) => Ok(RxMeta {
        len: meta.len,
        src: LinkAddr::from_socket_addr(meta.addr),
        gso_seg: meta.gso_seg,
        ecn: meta.ecn,
      }),
      Err(err) => Err(link_io(err)),
    };
    (out, page)
  }

  async fn recv_meta_bytes(&self, buf: BytesMut) -> (LinkResult<RxMeta>, BytesMut) {
    let (res, buf) = self.sock.recv_meta_from(ByteBufMut::new(buf)).await;
    let out = match res {
      Ok(meta) if meta.truncated => Err(LinkError::MsgTooLarge {
        max: meta.len,
        got: meta.len.saturating_add(1),
      }),
      Ok(meta) => Ok(RxMeta {
        len: meta.len,
        src: LinkAddr::from_socket_addr(meta.addr),
        gso_seg: meta.gso_seg,
        ecn: meta.ecn,
      }),
      Err(err) => Err(link_io(err)),
    };
    (out, buf.into_inner())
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
    if !gso_shape_ok(seg_li, seg_len) {
      return Some(Err(LinkError::SegLen));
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
    out_li: &mut [RxMeta],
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
      truncated: false,
    };
    let mut recv_into = |meta_li: &mut [UdpPktMeta]| {
      match self
        .sock
        .try_recv_slice_batch(&mut buf_li[..cnt], &mut meta_li[..cnt])
      {
        Some(Ok(n)) => {
          // The kernel already consumed the whole batch, so dropping it for one
          // truncated datagram would silently lose up to `n - 1` valid packets.
          // Compact the survivors down and report only truncated datagrams that
          // left nothing usable.
          let mut kept = 0usize;
          let mut cut = None;
          for idx in 0..n {
            let meta = meta_li[idx];
            if meta.truncated {
              cut.get_or_insert(meta);
              continue;
            }
            let len = meta.len.min(buf_li[idx].len());
            if kept != idx {
              let (head, tail) = buf_li.split_at_mut(idx);
              if head[kept].len() < len {
                // Callers must offer MTU-sized slots; silently dropping a
                // survivor here would hide a buffer-sizing bug.
                return Some(Err(LinkError::MsgTooLarge {
                  max: head[kept].len(),
                  got: len,
                }));
              }
              head[kept][..len].copy_from_slice(&tail[0][..len]);
            }
            out_li[kept] = RxMeta {
              len,
              src: LinkAddr::from_socket_addr(meta.addr),
              gso_seg: meta.gso_seg,
              ecn: meta.ecn,
            };
            kept += 1;
          }
          match cut {
            Some(meta) if kept == 0 => Some(Err(LinkError::MsgTooLarge {
              max: meta.len,
              got: meta.len.saturating_add(1),
            })),
            _ => Some(Ok(kept)),
          }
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
