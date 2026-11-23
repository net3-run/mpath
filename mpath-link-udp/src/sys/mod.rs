//! Platform batch send/recv dispatch and shared UDP socket utilities.
//!
//! Linux drives `sendmmsg`/`recvmmsg` (up to [`BATCH_MAX`] packets per call)
//! with a runtime-probed `UDP_SEGMENT` GSO path. Every other unix (macOS,
//! BSD) falls back to plain `sendmsg`/`recvmsg` loops -- no private Apple
//! symbols, identical behavior across glibc, musl and darwin.

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "linux")]
pub(crate) use linux as imp;

#[cfg(not(target_os = "linux"))]
pub(super) mod unix;
use std::{
  io,
  mem::{self, MaybeUninit, size_of, size_of_val},
  net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6},
  os::fd::{AsRawFd, RawFd},
  ptr,
};

use libc::c_int;
use mpath_link::{Error as LinkError, LinkAddr, Result as LinkResult};
use socket2::{SockAddr, Socket};
#[cfg(not(target_os = "linux"))]
pub(crate) use unix as imp;

/// Max datagrams moved by one syscall: `recvmmsg` depth on Linux, loop bound
/// elsewhere.
#[cfg(target_os = "linux")]
pub(super) const BATCH_MAX: usize = 64;

#[cfg(not(target_os = "linux"))]
pub(super) const BATCH_MAX: usize = 32;

/// Control buffer words: room for one `IP_TOS`/`IPV6_TCLASS` ancillary
/// message with size_t alignment.
pub(super) const CTRL_WORDS: usize = 8;

/// Segment size used to probe `UDP_SEGMENT` support at bind time.
#[cfg(target_os = "linux")]
pub(super) const GSO_PROBE_SEG: u16 = 1400;

/// Sets a socket option, returning the raw failure for required options.
pub(super) fn set_opt(fd: RawFd, level: c_int, name: c_int, val: c_int) -> io::Result<()> {
  let rc = unsafe {
    libc::setsockopt(
      fd,
      level,
      name,
      ptr::addr_of!(val).cast(),
      size_of_val(&val) as libc::socklen_t,
    )
  };
  if rc == 0 {
    Ok(())
  } else {
    Err(io::Error::last_os_error())
  }
}

/// Best-effort variant: option may be absent on the platform/kernel.
pub(super) fn set_opt_soft(fd: RawFd, level: c_int, name: c_int, val: c_int) {
  let _ = set_opt(fd, level, name, val);
}

/// Applies datagram-grade socket tuning shared by sync and async UDP carriers.
pub fn tune_socket(
  sock: &Socket,
  is_v6: bool,
  v6_dual: bool,
  send_buf: usize,
  recv_buf: usize,
  ecn_recv: bool,
  ecn_send: bool,
) -> io::Result<()> {
  sock.set_reuse_address(true)?;
  let _ = sock.set_send_buffer_size(send_buf);
  let _ = sock.set_recv_buffer_size(recv_buf);
  sock.set_nonblocking(true)?;
  let fd = sock.as_raw_fd();

  // Disable IP-layer fragmentation; end-to-end MTU is probed actively.
  #[cfg(target_os = "linux")]
  {
    if is_v6 {
      set_opt_soft(
        fd,
        libc::IPPROTO_IPV6,
        libc::IPV6_MTU_DISCOVER,
        libc::IPV6_PMTUDISC_PROBE,
      );
      if v6_dual {
        set_opt_soft(
          fd,
          libc::IPPROTO_IP,
          libc::IP_MTU_DISCOVER,
          libc::IP_PMTUDISC_PROBE,
        );
      }
    } else {
      set_opt_soft(
        fd,
        libc::IPPROTO_IP,
        libc::IP_MTU_DISCOVER,
        libc::IP_PMTUDISC_PROBE,
      );
    }
  }
  #[cfg(not(target_os = "linux"))]
  {
    let _ = v6_dual;
    if is_v6 {
      set_opt_soft(fd, libc::IPPROTO_IPV6, libc::IPV6_DONTFRAG, 1);
      if v6_dual {
        set_opt_soft(fd, libc::IPPROTO_IP, libc::IP_DONTFRAG, 1);
      }
    } else {
      set_opt_soft(fd, libc::IPPROTO_IP, libc::IP_DONTFRAG, 1);
    }
  }

  if ecn_recv {
    if !is_v6 || v6_dual {
      set_opt_soft(fd, libc::IPPROTO_IP, libc::IP_RECVTOS, 1);
    }
    if is_v6 {
      set_opt_soft(fd, libc::IPPROTO_IPV6, libc::IPV6_RECVTCLASS, 1);
    }
  }
  if ecn_send {
    if is_v6 {
      set_opt_soft(fd, libc::IPPROTO_IPV6, libc::IPV6_TCLASS, 0x2);
    } else {
      let _ = sock.set_tos_v4(0x2);
    }
  }
  #[cfg(any(
    target_os = "macos",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd"
  ))]
  set_opt_soft(fd, libc::SOL_SOCKET, libc::SO_NOSIGPIPE, 1);

  Ok(())
}

/// Decodes a `sockaddr_storage` partially populated by `recvfrom`/`recvmsg`/`recvmmsg`
/// without creating a reference over uninitialized trailing bytes.
pub(super) fn decode_addr(
  ss: &MaybeUninit<libc::sockaddr_storage>,
  namelen: libc::socklen_t,
) -> io::Result<SocketAddr> {
  let len = usize::try_from(namelen).unwrap_or(0);
  if len < size_of::<libc::sa_family_t>() || len > size_of::<libc::sockaddr_storage>() {
    return Err(io::Error::new(
      io::ErrorKind::InvalidData,
      format!("invalid sockaddr len {len}"),
    ));
  }
  // SAFETY: `len >= size_of::<sa_family_t>()` guarantees `ss_family` is initialized.
  let family = unsafe { ptr::addr_of!((*ss.as_ptr()).ss_family).read_unaligned() };
  match c_int::from(family) {
    libc::AF_INET => {
      if len < size_of::<libc::sockaddr_in>() {
        return Err(io::Error::new(
          io::ErrorKind::InvalidData,
          "truncated AF_INET sockaddr",
        ));
      }
      // SAFETY: `family == AF_INET` and `len >= size_of::<sockaddr_in>()`.
      let sin = unsafe { ss.as_ptr().cast::<libc::sockaddr_in>().read_unaligned() };
      Ok(SocketAddr::V4(SocketAddrV4::new(
        Ipv4Addr::from(sin.sin_addr.s_addr.to_ne_bytes()),
        u16::from_be(sin.sin_port),
      )))
    }
    libc::AF_INET6 => {
      if len < size_of::<libc::sockaddr_in6>() {
        return Err(io::Error::new(
          io::ErrorKind::InvalidData,
          "truncated AF_INET6 sockaddr",
        ));
      }
      // SAFETY: `family == AF_INET6` and `len >= size_of::<sockaddr_in6>()`.
      let sin6 = unsafe { ss.as_ptr().cast::<libc::sockaddr_in6>().read_unaligned() };
      Ok(SocketAddr::V6(SocketAddrV6::new(
        Ipv6Addr::from(sin6.sin6_addr.s6_addr),
        u16::from_be(sin6.sin6_port),
        sin6.sin6_flowinfo,
        sin6.sin6_scope_id,
      )))
    }
    fam => Err(io::Error::new(
      io::ErrorKind::InvalidData,
      format!("unexpected sockaddr family {fam}"),
    )),
  }
}

/// Extracts the ECN/traffic-class byte from received ancillary data; 0 when
/// no TOS/TCLASS message is present. Tolerates the darwin quirk of a 1-byte
/// `IPV6_TCLASS` payload.
pub(super) fn decode_ecn(hdr: &libc::msghdr) -> u8 {
  let mut ecn = 0u8;
  let mut c = unsafe { libc::CMSG_FIRSTHDR(hdr) };
  while !c.is_null() {
    let cmsg = unsafe { &*c };
    let tos = cmsg.cmsg_level == libc::IPPROTO_IP && cmsg.cmsg_type == libc::IP_TOS;
    let tclass = cmsg.cmsg_level == libc::IPPROTO_IPV6 && cmsg.cmsg_type == libc::IPV6_TCLASS;
    if tos || tclass {
      let data = unsafe { libc::CMSG_DATA(c) };
      let dlen = (cmsg.cmsg_len as usize).saturating_sub(unsafe { libc::CMSG_LEN(0) } as usize);
      ecn = if dlen >= 4 {
        unsafe { (data as *const c_int).read_unaligned() as u8 }
      } else if dlen >= 1 {
        unsafe { *data }
      } else {
        0
      };
    }
    c = unsafe { libc::CMSG_NXTHDR(hdr, c) };
  }
  ecn
}

/// Single-datagram `sendmsg` shared by software-split GSO and fallback loops.
pub(super) fn send_one(fd: RawFd, sa: &SockAddr, pkt: &[u8]) -> io::Result<()> {
  let mut hdr: libc::msghdr = unsafe { mem::zeroed() };
  let mut iov = libc::iovec {
    iov_base: pkt.as_ptr().cast_mut().cast(),
    iov_len: pkt.len() as _,
  };
  hdr.msg_name = sa.as_ptr().cast_mut().cast();
  hdr.msg_namelen = sa.len() as _;
  hdr.msg_iov = ptr::addr_of_mut!(iov);
  hdr.msg_iovlen = 1 as _;
  #[cfg(target_os = "linux")]
  let flags = libc::MSG_NOSIGNAL;
  #[cfg(not(target_os = "linux"))]
  let flags = 0;
  loop {
    let n = unsafe { libc::sendmsg(fd, &hdr, flags) };
    if n >= 0 {
      return Ok(());
    }
    let err = io::Error::last_os_error();
    if err.kind() == io::ErrorKind::Interrupted {
      continue;
    }
    return Err(err);
  }
}

/// Software-split GSO fallback shared across platforms.
pub(super) fn split_send_gso(
  fd: RawFd,
  sa: &SockAddr,
  buf: &[u8],
  seg_len: u16,
) -> io::Result<usize> {
  let seg_len = usize::from(seg_len);
  let mut sent = 0;
  let mut off = 0;
  while off < buf.len() {
    let end = (off + seg_len).min(buf.len());
    match send_one(fd, sa, &buf[off..end]) {
      Ok(()) => {
        sent += 1;
        off = end;
      }
      Err(err) if err.kind() == io::ErrorKind::WouldBlock && sent > 0 => break,
      Err(err) => return Err(err),
    }
  }
  Ok(sent)
}

/// Fast non-blocking `sendto`; returns `None` on `WouldBlock`.
pub fn try_send_to_raw(fd: RawFd, dst: &LinkAddr, buf: &[u8]) -> Option<LinkResult<usize>> {
  let Ok(sa) = dst.to_socket_addr() else {
    return Some(Err(LinkError::Addr));
  };
  let sock_addr = SockAddr::from(sa);
  #[cfg(target_os = "linux")]
  let flags = libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL;
  #[cfg(not(target_os = "linux"))]
  let flags = libc::MSG_DONTWAIT;
  loop {
    let n = unsafe {
      libc::sendto(
        fd,
        buf.as_ptr().cast(),
        buf.len() as _,
        flags,
        sock_addr.as_ptr().cast(),
        sock_addr.len() as _,
      )
    };
    if n >= 0 {
      return Some(Ok(n as usize));
    }
    let err = io::Error::last_os_error();
    match err.kind() {
      io::ErrorKind::Interrupted => continue,
      io::ErrorKind::WouldBlock => return None,
      _ => return Some(Err(LinkError::Io(err))),
    }
  }
}

/// Fast non-blocking `recvfrom`; returns `None` on `WouldBlock`.
pub fn try_recv_from_raw(fd: RawFd, buf: &mut [u8]) -> Option<LinkResult<(usize, LinkAddr)>> {
  if buf.is_empty() {
    return None;
  }
  loop {
    let mut storage = MaybeUninit::<libc::sockaddr_storage>::uninit();
    let mut addr_len = size_of::<libc::sockaddr_storage>() as libc::socklen_t;
    let n = unsafe {
      libc::recvfrom(
        fd,
        buf.as_mut_ptr().cast(),
        buf.len() as _,
        libc::MSG_DONTWAIT,
        storage.as_mut_ptr().cast(),
        &mut addr_len,
      )
    };
    if n >= 0 {
      let Ok(sa) = decode_addr(&storage, addr_len) else {
        return Some(Err(LinkError::Addr));
      };
      return Some(Ok((n as usize, LinkAddr::from_socket_addr(sa))));
    }
    let err = io::Error::last_os_error();
    match err.kind() {
      io::ErrorKind::Interrupted => continue,
      io::ErrorKind::WouldBlock => return None,
      _ => return Some(Err(LinkError::Io(err))),
    }
  }
}
