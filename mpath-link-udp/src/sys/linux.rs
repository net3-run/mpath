//! Linux fast path: `sendmmsg`/`recvmmsg` batch syscalls plus a
//! runtime-probed `UDP_SEGMENT` GSO send (both contiguous and vectored)
//! with latch-off fallback.

use std::{
  io,
  mem::{self, MaybeUninit, size_of},
  os::fd::RawFd,
  ptr::{self, null_mut},
  sync::atomic::{AtomicBool, Ordering},
};

use libc::{c_int, c_uint};
use mpath_link::{Error as LinkError, LinkAddr, LinkRecvMeta, Result as LinkResult, RxSlot};
use socket2::SockAddr;

use super::{
  BATCH_MAX, CTRL_WORDS, GSO_PROBE_SEG, decode_addr, decode_ecn, send_one, split_send_gso,
  try_send_to_raw,
};

const VEC_GSO_MAX: usize = 16;
const MMSG_BATCH_CAP: usize = 32;

/// Converts `MSG_*` flags between `c_int` (glibc) and `c_uint` (musl `sendmmsg`/`recvmmsg`).
#[cfg(target_env = "musl")]
#[inline]
const fn mmsg_flag(flag: c_int) -> c_uint {
  flag as c_uint
}

#[cfg(not(target_env = "musl"))]
#[inline]
const fn mmsg_flag(flag: c_int) -> c_int {
  flag
}

/// Probes `UDP_SEGMENT` support by toggling the socket option; resets it to
/// 0 afterwards so the per-send cmsg remains the only trigger (quinn#2575).
pub fn probe_gso(fd: RawFd) -> bool {
  if super::set_opt(
    fd,
    libc::SOL_UDP,
    libc::UDP_SEGMENT,
    c_int::from(GSO_PROBE_SEG),
  )
  .is_err()
  {
    return false;
  }
  super::set_opt_soft(fd, libc::SOL_UDP, libc::UDP_SEGMENT, 0);
  true
}

/// `sendmmsg` one syscall worth of datagrams (capped at [`BATCH_MAX`]);
/// returns the accepted packet count.
pub(crate) fn send_batch(fd: RawFd, sa: &SockAddr, pkt_li: &[&[u8]]) -> io::Result<usize> {
  let cnt = pkt_li.len().min(BATCH_MAX);
  if cnt == 0 {
    return Ok(0);
  }
  let mut hdr_li: [libc::mmsghdr; BATCH_MAX] = unsafe { mem::zeroed() };
  let mut iov_li: [libc::iovec; BATCH_MAX] = unsafe { mem::zeroed() };
  let sa_ptr = sa.as_ptr().cast_mut().cast();
  let sa_len = sa.len();
  for (i, pkt) in pkt_li.iter().take(cnt).enumerate() {
    iov_li[i].iov_base = (*pkt).as_ptr().cast_mut().cast();
    iov_li[i].iov_len = pkt.len() as _;
    let h = &mut hdr_li[i].msg_hdr;
    h.msg_name = sa_ptr;
    h.msg_namelen = sa_len as _;
    h.msg_iov = ptr::addr_of_mut!(iov_li[i]);
    h.msg_iovlen = 1 as _;
  }
  loop {
    let n = unsafe {
      libc::sendmmsg(
        fd,
        hdr_li.as_mut_ptr(),
        cnt as _,
        mmsg_flag(libc::MSG_NOSIGNAL),
      )
    };
    if n >= 0 {
      return Ok(n as usize);
    }
    let err = io::Error::last_os_error();
    if err.kind() == io::ErrorKind::Interrupted {
      continue;
    }
    return Err(err);
  }
}

/// Non-blocking `sendmmsg` wrapper returning `None` on `WouldBlock`.
pub fn try_send_mmsg_raw(fd: RawFd, dst: &LinkAddr, pkt_li: &[&[u8]]) -> Option<LinkResult<usize>> {
  let Ok(sa) = dst.to_socket_addr() else {
    return Some(Err(LinkError::Addr));
  };
  let cnt = pkt_li.len().min(MMSG_BATCH_CAP);
  if cnt == 0 {
    return Some(Ok(0));
  }
  let sock_addr = SockAddr::from(sa);
  let mut hdr_li: [libc::mmsghdr; MMSG_BATCH_CAP] = unsafe { mem::zeroed() };
  let mut iov_li: [libc::iovec; MMSG_BATCH_CAP] = unsafe { mem::zeroed() };
  let sa_ptr = sock_addr.as_ptr().cast_mut().cast();
  let sa_len = sock_addr.len();
  for (i, pkt) in pkt_li.iter().take(cnt).enumerate() {
    iov_li[i].iov_base = (*pkt).as_ptr().cast_mut().cast();
    iov_li[i].iov_len = pkt.len() as _;
    let h = &mut hdr_li[i].msg_hdr;
    h.msg_name = sa_ptr;
    h.msg_namelen = sa_len as _;
    h.msg_iov = ptr::addr_of_mut!(iov_li[i]);
    h.msg_iovlen = 1 as _;
  }
  loop {
    let n = unsafe {
      libc::sendmmsg(
        fd,
        hdr_li.as_mut_ptr(),
        cnt as _,
        mmsg_flag(libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL),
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

/// Vectored non-blocking `UDP_SEGMENT` GSO send directly over caller slices
/// without intermediate concatenation copy. Returns total bytes sent.
pub fn try_send_gso_vectored_raw(
  fd: RawFd,
  dst: &LinkAddr,
  seg_li: &[&[u8]],
  seg_len: u16,
  gso_on: &AtomicBool,
) -> Option<LinkResult<usize>> {
  if !gso_on.load(Ordering::Relaxed)
    || seg_len == 0
    || seg_li.is_empty()
    || seg_li.len() > VEC_GSO_MAX
  {
    return None;
  }
  if seg_li.len() == 1 {
    return try_send_to_raw(fd, dst, seg_li[0]);
  }
  let Ok(sa) = dst.to_socket_addr() else {
    return Some(Err(LinkError::Addr));
  };
  let sock_addr = SockAddr::from(sa);
  let mut hdr: libc::msghdr = unsafe { mem::zeroed() };
  let mut iov_li: [libc::iovec; VEC_GSO_MAX] = unsafe { mem::zeroed() };
  for (i, seg) in seg_li.iter().enumerate() {
    iov_li[i].iov_base = (*seg).as_ptr().cast_mut().cast();
    iov_li[i].iov_len = seg.len() as _;
  }
  let mut ctrl = [0u64; CTRL_WORDS];
  let space = unsafe { libc::CMSG_SPACE(size_of::<u16>() as c_uint) } as usize;
  if space > mem::size_of_val(&ctrl) {
    return None;
  }
  hdr.msg_name = sock_addr.as_ptr().cast_mut().cast();
  hdr.msg_namelen = sock_addr.len() as _;
  hdr.msg_iov = iov_li.as_mut_ptr();
  hdr.msg_iovlen = seg_li.len() as _;
  hdr.msg_control = ctrl.as_mut_ptr().cast();
  hdr.msg_controllen = space as _;
  let cmsg = ctrl.as_mut_ptr().cast::<libc::cmsghdr>();
  // SAFETY: `ctrl` is u64-aligned with capacity >= `CMSG_SPACE(sizeof(u16))`
  // and lives for the synchronous `sendmsg` duration.
  unsafe {
    (*cmsg).cmsg_len = libc::CMSG_LEN(size_of::<u16>() as c_uint) as _;
    (*cmsg).cmsg_level = libc::SOL_UDP;
    (*cmsg).cmsg_type = libc::UDP_SEGMENT;
    (libc::CMSG_DATA(cmsg) as *mut u16).write_unaligned(seg_len);
  }
  loop {
    let n = unsafe { libc::sendmsg(fd, &hdr, libc::MSG_NOSIGNAL | libc::MSG_DONTWAIT) };
    if n >= 0 {
      return Some(Ok(n as usize));
    }
    let err = io::Error::last_os_error();
    if err.kind() == io::ErrorKind::Interrupted {
      continue;
    }
    if matches!(
      err.raw_os_error(),
      Some(libc::EINVAL) | Some(libc::EIO) | Some(libc::ENOPROTOOPT) | Some(libc::EPERM)
    ) {
      gso_on.store(false, Ordering::Relaxed);
    }
    return None;
  }
}

/// GSO send of `buf` as `seg_len`-sized segments.
pub(crate) fn send_gso(
  fd: RawFd,
  sa: &SockAddr,
  buf: &[u8],
  seg_len: u16,
  gso_on: &mut bool,
) -> io::Result<usize> {
  if seg_len == 0 || buf.is_empty() {
    return Ok(0);
  }
  if usize::from(seg_len) >= buf.len() {
    send_one(fd, sa, buf)?;
    return Ok(1);
  }
  let seg_cnt = buf.len().div_ceil(usize::from(seg_len));
  if *gso_on && seg_cnt <= 64 {
    let mut hdr: libc::msghdr = unsafe { mem::zeroed() };
    let mut iov = libc::iovec {
      iov_base: buf.as_ptr().cast_mut().cast(),
      iov_len: buf.len() as _,
    };
    let mut ctrl = [0u64; CTRL_WORDS];
    hdr.msg_name = sa.as_ptr().cast_mut().cast();
    hdr.msg_namelen = sa.len() as _;
    hdr.msg_iov = ptr::addr_of_mut!(iov);
    hdr.msg_iovlen = 1 as _;
    hdr.msg_control = ctrl.as_mut_ptr().cast();
    hdr.msg_controllen = unsafe { libc::CMSG_SPACE(size_of::<u16>() as c_uint) } as _;
    let cmsg = ctrl.as_mut_ptr().cast::<libc::cmsghdr>();
    unsafe {
      (*cmsg).cmsg_len = libc::CMSG_LEN(size_of::<u16>() as c_uint) as _;
      (*cmsg).cmsg_level = libc::SOL_UDP;
      (*cmsg).cmsg_type = libc::UDP_SEGMENT;
      (libc::CMSG_DATA(cmsg) as *mut u16).write_unaligned(seg_len);
    }
    loop {
      let n = unsafe { libc::sendmsg(fd, &hdr, libc::MSG_NOSIGNAL) };
      if n >= 0 {
        return Ok(buf.len().div_ceil(usize::from(seg_len)));
      }
      let err = io::Error::last_os_error();
      match err.kind() {
        io::ErrorKind::Interrupted => continue,
        io::ErrorKind::WouldBlock => return Err(err),
        _ => {}
      }
      if matches!(
        err.raw_os_error(),
        Some(libc::EINVAL) | Some(libc::EIO) | Some(libc::ENOPROTOOPT) | Some(libc::EPERM)
      ) {
        *gso_on = false;
        break;
      }
      return Err(err);
    }
  }
  split_send_gso(fd, sa, buf, seg_len)
}

/// Non-blocking `recvmmsg` directly into caller slices (`buf_li`), populating `out_li`
/// with `(len, src)`. Returns `Some(Ok(0))` on `WouldBlock` so callers never mistake
/// an empty socket queue for an unsupported carrier.
pub fn try_recv_mmsg_raw(
  fd: RawFd,
  buf_li: &mut [&mut [u8]],
  out_li: &mut [(usize, LinkAddr)],
) -> Option<LinkResult<usize>> {
  let cnt = buf_li.len().min(out_li.len()).min(MMSG_BATCH_CAP);
  if cnt == 0 {
    return Some(Ok(0));
  }
  let mut hdr_li: [libc::mmsghdr; MMSG_BATCH_CAP] = unsafe { mem::zeroed() };
  let mut iov_li: [libc::iovec; MMSG_BATCH_CAP] = unsafe { mem::zeroed() };
  let mut name_li = [MaybeUninit::<libc::sockaddr_storage>::uninit(); MMSG_BATCH_CAP];
  for (i, buf) in buf_li.iter_mut().take(cnt).enumerate() {
    iov_li[i].iov_base = buf.as_mut_ptr().cast();
    iov_li[i].iov_len = buf.len() as _;
    let h = &mut hdr_li[i].msg_hdr;
    h.msg_name = name_li[i].as_mut_ptr().cast();
    h.msg_namelen = size_of::<libc::sockaddr_storage>() as _;
    h.msg_iov = ptr::addr_of_mut!(iov_li[i]);
    h.msg_iovlen = 1 as _;
  }
  let n = loop {
    let n = unsafe {
      libc::recvmmsg(
        fd,
        hdr_li.as_mut_ptr(),
        cnt as _,
        mmsg_flag(libc::MSG_DONTWAIT),
        null_mut(),
      )
    };
    if n >= 0 {
      break n as usize;
    }
    let err = io::Error::last_os_error();
    match err.kind() {
      io::ErrorKind::Interrupted => continue,
      io::ErrorKind::WouldBlock => return Some(Ok(0)),
      _ => return Some(Err(LinkError::Io(err))),
    }
  };
  for i in 0..n {
    let Ok(sa) = decode_addr(&name_li[i], hdr_li[i].msg_hdr.msg_namelen) else {
      return Some(Err(LinkError::Addr));
    };
    out_li[i] = (hdr_li[i].msg_len as usize, LinkAddr::from_socket_addr(sa));
  }
  Some(Ok(n))
}

/// `recvmmsg` up to [`BATCH_MAX`] datagrams into `out`.
pub(crate) fn recv_batch(fd: RawFd, out: &mut [RxSlot<'_>]) -> io::Result<usize> {
  let cnt = out.len().min(BATCH_MAX);
  if cnt == 0 {
    return Ok(0);
  }
  let mut hdr_li: [libc::mmsghdr; BATCH_MAX] = unsafe { mem::zeroed() };
  let mut iov_li: [libc::iovec; BATCH_MAX] = unsafe { mem::zeroed() };
  let mut name_li = [MaybeUninit::<libc::sockaddr_storage>::uninit(); BATCH_MAX];
  let mut ctrl = [[0u64; CTRL_WORDS]; BATCH_MAX];
  for (i, slot) in out.iter_mut().take(cnt).enumerate() {
    iov_li[i].iov_base = slot.buf.as_mut_ptr().cast();
    iov_li[i].iov_len = slot.buf.len() as _;
    let h = &mut hdr_li[i].msg_hdr;
    h.msg_name = name_li[i].as_mut_ptr().cast();
    h.msg_namelen = size_of::<libc::sockaddr_storage>() as _;
    h.msg_iov = ptr::addr_of_mut!(iov_li[i]);
    h.msg_iovlen = 1 as _;
    h.msg_control = ctrl[i].as_mut_ptr().cast();
    h.msg_controllen = (CTRL_WORDS * size_of::<u64>()) as _;
  }
  let n = loop {
    let n = unsafe { libc::recvmmsg(fd, hdr_li.as_mut_ptr(), cnt as _, 0, null_mut()) };
    if n >= 0 {
      break n as usize;
    }
    let err = io::Error::last_os_error();
    if err.kind() == io::ErrorKind::Interrupted {
      continue;
    }
    return Err(err);
  };
  for ((slot, hdr), name) in out
    .iter_mut()
    .zip(hdr_li.iter())
    .zip(name_li.iter())
    .take(n)
  {
    let src = decode_addr(name, hdr.msg_hdr.msg_namelen)?;
    let len = hdr.msg_len as usize;
    slot.src = LinkAddr::from_socket_addr(src);
    slot.meta = LinkRecvMeta {
      len,
      stride: len,
      ecn: decode_ecn(&hdr.msg_hdr),
    };
  }
  Ok(n)
}
