//! Portable unix path (macOS, BSD): plain `sendmsg`/`recvmsg` loops with
//! no private Apple symbols, compiling identically across darwin and musl.

use std::{
  io,
  mem::{self, MaybeUninit, size_of},
  os::fd::RawFd,
  ptr,
};

use mpath_link::{LinkAddr, LinkRecvMeta, RxSlot};
use socket2::SockAddr;

use super::{BATCH_MAX, CTRL_WORDS, decode_addr, decode_ecn, send_one, split_send_gso};

/// No kernel GSO on this platform; the pool starts with software split.
pub(crate) const fn probe_gso(_fd: RawFd) -> bool {
  false
}

/// Sends `pkt_li` as consecutive datagrams; stops early on `WouldBlock` once
/// at least one packet moved.
pub(crate) fn send_batch(fd: RawFd, sa: &SockAddr, pkt_li: &[&[u8]]) -> io::Result<usize> {
  let mut sent = 0;
  for pkt in pkt_li.iter().take(BATCH_MAX) {
    match send_one(fd, sa, pkt) {
      Ok(()) => sent += 1,
      Err(err) if err.kind() == io::ErrorKind::WouldBlock && sent > 0 => break,
      Err(err) => return Err(err),
    }
  }
  Ok(sent)
}

/// GSO emulation: splits `buf` into `seg_len` datagrams. `gso_on` is unused
/// here -- this platform never enables the kernel path.
pub(crate) fn send_gso(
  fd: RawFd,
  sa: &SockAddr,
  buf: &[u8],
  seg_len: u16,
  _gso_on: &mut bool,
) -> io::Result<usize> {
  if seg_len == 0 || buf.is_empty() {
    return Ok(0);
  }
  if usize::from(seg_len) >= buf.len() {
    send_one(fd, sa, buf)?;
    return Ok(1);
  }
  split_send_gso(fd, sa, buf, seg_len)
}

/// `recvmsg` loop filling `out`; stops at the first empty socket.
pub(crate) fn recv_batch(fd: RawFd, out: &mut [RxSlot<'_>]) -> io::Result<usize> {
  let mut got = 0;
  for slot in out.iter_mut() {
    let mut name = MaybeUninit::<libc::sockaddr_storage>::uninit();
    let mut ctrl = [0u64; CTRL_WORDS];
    let mut hdr: libc::msghdr = unsafe { mem::zeroed() };
    let mut iov = libc::iovec {
      iov_base: slot.buf.as_mut_ptr().cast(),
      iov_len: slot.buf.len() as _,
    };
    hdr.msg_name = name.as_mut_ptr().cast();
    hdr.msg_namelen = size_of::<libc::sockaddr_storage>() as _;
    hdr.msg_iov = ptr::addr_of_mut!(iov);
    hdr.msg_iovlen = 1 as _;
    hdr.msg_control = ctrl.as_mut_ptr().cast();
    hdr.msg_controllen = (CTRL_WORDS * size_of::<u64>()) as _;
    let n = loop {
      let n = unsafe { libc::recvmsg(fd, &mut hdr, 0) };
      if n >= 0 {
        break n as usize;
      }
      let err = io::Error::last_os_error();
      if err.kind() == io::ErrorKind::Interrupted {
        continue;
      }
      // Queue drained: earlier datagrams stay valid, report them.
      if err.kind() == io::ErrorKind::WouldBlock && got > 0 {
        return Ok(got);
      }
      return Err(err);
    };
    slot.src = LinkAddr::from_socket_addr(decode_addr(&name, hdr.msg_namelen)?);
    slot.meta = LinkRecvMeta {
      len: n,
      stride: n,
      ecn: decode_ecn(&hdr),
    };
    got += 1;
    if got == BATCH_MAX {
      break;
    }
  }
  Ok(got)
}
