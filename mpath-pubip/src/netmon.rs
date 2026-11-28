use std::{cell::RefCell, collections::VecDeque, future::Future, rc::Rc, time::Duration};

use qio::{sync::Notify, time::sleep};

use crate::{
  addr::{IpFamily, LocalNetInfo, scan_local_iface_li},
  error::Result,
};

/// Normalized OS network topology/connectivity change event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NetChangeKind {
  LinkUp,
  LinkDown,
  AddrChanged,
  RouteChanged,
  Unknown,
}

/// Platform-neutral network change notification emitted by a [`NetChangeSource`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NetChangeEvent {
  pub kind: NetChangeKind,
  pub family: Option<IpFamily>,
  pub if_index: u32,
}

/// Asynchronous source of OS network online/offline/address/route change events.
///
/// Abstracts Linux `AF_NETLINK`, macOS `PF_ROUTE`, Windows interface change
/// notifications, and deterministic mock sources behind one static async trait.
pub trait NetChangeSource {
  fn next_change(&mut self) -> impl Future<Output = Result<NetChangeEvent>>;
}

/// Deterministic in-memory [`NetChangeSource`] for tests and simulations.
#[derive(Clone, Default)]
pub struct MockNetChangeSource {
  queue: Rc<RefCell<VecDeque<NetChangeEvent>>>,
  notify: Rc<Notify>,
}

impl MockNetChangeSource {
  #[must_use]
  pub fn new() -> Self {
    Self::default()
  }

  pub fn push(&self, ev: NetChangeEvent) {
    self.queue.borrow_mut().push_back(ev);
    self.notify.notify_waiter_li();
  }
}

impl NetChangeSource for MockNetChangeSource {
  async fn next_change(&mut self) -> Result<NetChangeEvent> {
    loop {
      if let Some(ev) = self.queue.borrow_mut().pop_front() {
        return Ok(ev);
      }
      self.notify.notified().await;
    }
  }
}

/// Portable polling fallback monitor comparing interface fingerprints periodically.
pub struct PollNetMonitor {
  last: LocalNetInfo,
  interval: Duration,
}

impl PollNetMonitor {
  #[must_use]
  pub fn new(interval: Duration) -> Self {
    Self {
      last: scan_local_iface_li(),
      interval: interval.max(Duration::from_millis(500)),
    }
  }
}

impl NetChangeSource for PollNetMonitor {
  async fn next_change(&mut self) -> Result<NetChangeEvent> {
    loop {
      sleep(self.interval).await;
      let cur = scan_local_iface_li();
      if cur.fingerprint != self.last.fingerprint {
        let kind = if !self.last.has_non_loopback_up && cur.has_non_loopback_up {
          NetChangeKind::LinkUp
        } else if self.last.has_non_loopback_up && !cur.has_non_loopback_up {
          NetChangeKind::LinkDown
        } else {
          NetChangeKind::AddrChanged
        };
        let family = if cur.public_v6_li != self.last.public_v6_li {
          Some(IpFamily::V6)
        } else if cur.public_v4_li != self.last.public_v4_li || cur.lan_v4_li != self.last.lan_v4_li
        {
          Some(IpFamily::V4)
        } else {
          None
        };
        self.last = cur;
        return Ok(NetChangeEvent {
          kind,
          family,
          if_index: 0,
        });
      }
    }
  }
}

#[cfg(target_os = "linux")]
mod linux {
  use std::{
    ffi::CStr,
    io::{Error as IoError, ErrorKind},
    mem::zeroed,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
  };

  use qio::{
    current_driver,
    watch::{RawPollKind, WatchDriver},
  };

  use super::{NetChangeEvent, NetChangeKind, NetChangeSource};
  use crate::{
    addr::{IpFamily, is_virtual_iface},
    error::{Error, Result},
  };

  const IFF_UP_RUNNING: u32 = (libc::IFF_UP | libc::IFF_RUNNING) as u32;
  const NL_GROUPS: u32 = (libc::RTMGRP_LINK
    | libc::RTMGRP_IPV4_IFADDR
    | libc::RTMGRP_IPV6_IFADDR
    | libc::RTMGRP_IPV4_ROUTE
    | libc::RTMGRP_IPV6_ROUTE) as u32;

  #[repr(C)]
  #[derive(Clone, Copy)]
  struct RtMsg {
    rtm_family: u8,
  }

  /// Zero-thread Linux `AF_NETLINK` (`NETLINK_ROUTE`) monitor integrated into `qio`'s event loop.
  pub struct LinuxNetlinkMonitor {
    fd: OwnedFd,
  }

  impl LinuxNetlinkMonitor {
    pub fn open() -> Result<Self> {
      // SAFETY: opens a non-blocking CLOEXEC netlink route socket owned by `OwnedFd`.
      let raw = unsafe {
        libc::socket(
          libc::AF_NETLINK,
          libc::SOCK_RAW | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
          libc::NETLINK_ROUTE,
        )
      };
      if raw < 0 {
        return Err(Error::Io(IoError::last_os_error()));
      }
      // SAFETY: `raw` is a newly created valid socket descriptor.
      let fd = unsafe { OwnedFd::from_raw_fd(raw) };
      // SAFETY: zero-initialized `sockaddr_nl` with only family/groups populated.
      let mut sa: libc::sockaddr_nl = unsafe { zeroed() };
      sa.nl_family = libc::AF_NETLINK as libc::sa_family_t;
      sa.nl_groups = NL_GROUPS;
      // SAFETY: `fd` and `sa` point to valid initialized kernel arguments.
      let rc = unsafe {
        libc::bind(
          fd.as_raw_fd(),
          (&raw const sa).cast::<libc::sockaddr>(),
          size_of::<libc::sockaddr_nl>() as libc::socklen_t,
        )
      };
      if rc < 0 {
        return Err(Error::Io(IoError::last_os_error()));
      }
      Ok(Self { fd })
    }
  }

  impl NetChangeSource for LinuxNetlinkMonitor {
    async fn next_change(&mut self) -> Result<NetChangeEvent> {
      let mut buf = [0u8; 8192];
      loop {
        let ready = current_driver()
          .raw_fd_wait(self.fd.as_raw_fd(), RawPollKind::Read)
          .await?;
        if ready.err {
          return Err(Error::NetMonitorUnavailable);
        }
        // SAFETY: non-blocking recv into stack buffer `buf`.
        let n = unsafe {
          libc::recv(
            self.fd.as_raw_fd(),
            buf.as_mut_ptr().cast::<libc::c_void>(),
            buf.len(),
            0,
          )
        };
        if n < 0 {
          let err = IoError::last_os_error();
          if err.kind() == ErrorKind::WouldBlock || err.kind() == ErrorKind::Interrupted {
            continue;
          }
          return Err(Error::Io(err));
        }
        if let Some(ev) = parse_netlink_events(&buf[..(n as usize)]) {
          return Ok(ev);
        }
      }
    }
  }

  fn nlmsg_align(len: usize) -> usize {
    (len + 3) & !3
  }

  fn iface_is_virtual(if_index: u32) -> bool {
    if if_index == 0 {
      return false;
    }
    let mut name_buf = [0 as libc::c_char; libc::IF_NAMESIZE];
    // SAFETY: `if_indextoname` writes at most `IF_NAMESIZE` NUL-terminated bytes into `name_buf`.
    let ptr = unsafe { libc::if_indextoname(if_index, name_buf.as_mut_ptr()) };
    if ptr.is_null() {
      return false;
    }
    // SAFETY: `if_indextoname` returned a non-null NUL-terminated interface name.
    let name = unsafe { CStr::from_ptr(ptr) }.to_string_lossy();
    is_virtual_iface(&name)
  }

  /// Checks `IFLA_IFNAME` carried by a `RTM_DELLINK` message.
  ///
  /// The kernel removes the index before the event is delivered, so
  /// `if_indextoname` fails and the name must come from the message itself;
  /// otherwise every removed `veth*` looks like a physical link loss.
  fn dellink_is_virtual(payload: &[u8]) -> bool {
    let mut off = size_of::<libc::ifinfomsg>();
    while off + 4 <= payload.len() {
      let len = usize::from(u16::from_ne_bytes([payload[off], payload[off + 1]]));
      let kind = u16::from_ne_bytes([payload[off + 2], payload[off + 3]]);
      if len < 4 || off + len > payload.len() {
        break;
      }
      if kind == libc::IFLA_IFNAME as u16 {
        let name_bytes = &payload[off + 4..off + len];
        let end = name_bytes
          .iter()
          .position(|&byte| byte == 0)
          .unwrap_or(name_bytes.len());
        return is_virtual_iface(&String::from_utf8_lossy(&name_bytes[..end]));
      }
      off += (len + 3) & !3;
    }
    false
  }

  fn parse_netlink_events(raw: &[u8]) -> Option<NetChangeEvent> {
    let hdr_sz = size_of::<libc::nlmsghdr>();
    let mut off = 0usize;
    let mut fallback: Option<NetChangeEvent> = None;

    while off + hdr_sz <= raw.len() {
      // SAFETY: `off + hdr_sz <= raw.len()`; `read_unaligned` handles arbitrary slice alignment.
      let hdr = unsafe {
        raw
          .as_ptr()
          .add(off)
          .cast::<libc::nlmsghdr>()
          .read_unaligned()
      };
      let mlen = hdr.nlmsg_len as usize;
      if mlen < hdr_sz || off + mlen > raw.len() {
        break;
      }
      let payload = &raw[off + hdr_sz..off + mlen];
      match hdr.nlmsg_type {
        libc::RTM_NEWLINK | libc::RTM_DELLINK => {
          if payload.len() >= size_of::<libc::ifinfomsg>() {
            // SAFETY: `payload` contains an aligned or unaligned `ifinfomsg` struct.
            let info = unsafe { payload.as_ptr().cast::<libc::ifinfomsg>().read_unaligned() };
            let idx = info.ifi_index as u32;
            let virtual_iface = iface_is_virtual(idx)
              || (hdr.nlmsg_type == libc::RTM_DELLINK && dellink_is_virtual(payload));
            if !virtual_iface {
              let kind = if hdr.nlmsg_type == libc::RTM_DELLINK
                || (info.ifi_flags & IFF_UP_RUNNING) != IFF_UP_RUNNING
              {
                NetChangeKind::LinkDown
              } else {
                NetChangeKind::LinkUp
              };
              return Some(NetChangeEvent {
                kind,
                family: None,
                if_index: idx,
              });
            }
          }
        }
        libc::RTM_NEWADDR | libc::RTM_DELADDR => {
          if payload.len() >= size_of::<libc::ifaddrmsg>() {
            // SAFETY: `payload` contains an `ifaddrmsg` header.
            let info = unsafe { payload.as_ptr().cast::<libc::ifaddrmsg>().read_unaligned() };
            if !iface_is_virtual(info.ifa_index) {
              let family = match i32::from(info.ifa_family) {
                libc::AF_INET => Some(IpFamily::V4),
                libc::AF_INET6 => Some(IpFamily::V6),
                _ => None,
              };
              return Some(NetChangeEvent {
                kind: NetChangeKind::AddrChanged,
                family,
                if_index: info.ifa_index,
              });
            }
          }
        }
        libc::RTM_NEWROUTE | libc::RTM_DELROUTE if payload.len() >= size_of::<RtMsg>() => {
          // SAFETY: `rtm_family` is the first byte of Linux `struct rtmsg`.
          let info = unsafe { payload.as_ptr().cast::<RtMsg>().read_unaligned() };
          let family = match i32::from(info.rtm_family) {
            libc::AF_INET => Some(IpFamily::V4),
            libc::AF_INET6 => Some(IpFamily::V6),
            _ => None,
          };
          fallback = Some(NetChangeEvent {
            kind: NetChangeKind::RouteChanged,
            family,
            if_index: 0,
          });
        }
        _ => {}
      }
      off += nlmsg_align(mlen);
    }

    fallback
  }
}

#[cfg(target_os = "macos")]
mod mac {
  use std::{
    io::{Error as IoError, ErrorKind},
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
  };

  use qio::{
    current_driver,
    watch::{RawPollKind, WatchDriver},
  };

  use super::{NetChangeEvent, NetChangeKind, NetChangeSource};
  use crate::error::{Error, Result};

  /// Zero-thread macOS `PF_ROUTE` monitor integrated into `qio`'s `kqueue` loop.
  pub struct MacRouteMonitor {
    fd: OwnedFd,
  }

  impl MacRouteMonitor {
    pub fn open() -> Result<Self> {
      // SAFETY: opens a BSD routing socket and sets O_NONBLOCK | FD_CLOEXEC.
      let raw = unsafe { libc::socket(libc::PF_ROUTE, libc::SOCK_RAW, libc::AF_UNSPEC) };
      if raw < 0 {
        return Err(Error::Io(IoError::last_os_error()));
      }
      // SAFETY: `raw` is a fresh valid fd.
      let fd = unsafe { OwnedFd::from_raw_fd(raw) };
      // SAFETY: setting O_NONBLOCK and FD_CLOEXEC on valid fd.
      unsafe {
        libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK);
        libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC);
      }
      Ok(Self { fd })
    }
  }

  impl NetChangeSource for MacRouteMonitor {
    async fn next_change(&mut self) -> Result<NetChangeEvent> {
      let mut buf = [0u8; 4096];
      loop {
        let ready = current_driver()
          .raw_fd_wait(self.fd.as_raw_fd(), RawPollKind::Read)
          .await?;
        if ready.err {
          return Err(Error::NetMonitorUnavailable);
        }
        // SAFETY: reads available routing message into `buf`.
        let n = unsafe {
          libc::recv(
            self.fd.as_raw_fd(),
            buf.as_mut_ptr().cast::<libc::c_void>(),
            buf.len(),
            0,
          )
        };
        if n < 0 {
          let err = IoError::last_os_error();
          if err.kind() == ErrorKind::WouldBlock || err.kind() == ErrorKind::Interrupted {
            continue;
          }
          return Err(Error::Io(err));
        }
        if n >= 4 {
          let rtm_type = i32::from(buf[3]);
          let kind = match rtm_type {
            libc::RTM_NEWADDR | libc::RTM_DELADDR => NetChangeKind::AddrChanged,
            libc::RTM_IFINFO => NetChangeKind::LinkUp,
            libc::RTM_ADD | libc::RTM_DELETE | libc::RTM_CHANGE => NetChangeKind::RouteChanged,
            _ => NetChangeKind::Unknown,
          };
          return Ok(NetChangeEvent {
            kind,
            family: None,
            if_index: 0,
          });
        }
      }
    }
  }
}

enum PlatformInner {
  #[cfg(target_os = "linux")]
  Linux(linux::LinuxNetlinkMonitor),
  #[cfg(target_os = "macos")]
  Mac(mac::MacRouteMonitor),
  Poll(PollNetMonitor),
}

/// Platform-native OS network change monitor with zero dynamic dispatch.
pub struct PlatformNetMonitor(PlatformInner);

impl PlatformNetMonitor {
  /// Opens the native OS kernel event monitor (`NETLINK_ROUTE` on Linux, `PF_ROUTE` on macOS)
  /// or falls back cleanly to [`PollNetMonitor`] in restricted sandboxes / other OSes.
  #[must_use]
  pub fn open() -> Self {
    #[cfg(target_os = "linux")]
    if let Ok(nl) = linux::LinuxNetlinkMonitor::open() {
      return Self(PlatformInner::Linux(nl));
    }
    #[cfg(target_os = "macos")]
    if let Ok(mr) = mac::MacRouteMonitor::open() {
      return Self(PlatformInner::Mac(mr));
    }
    Self(PlatformInner::Poll(PollNetMonitor::new(
      Duration::from_secs(5),
    )))
  }
}

impl NetChangeSource for PlatformNetMonitor {
  async fn next_change(&mut self) -> Result<NetChangeEvent> {
    match &mut self.0 {
      #[cfg(target_os = "linux")]
      PlatformInner::Linux(nl) => nl.next_change().await,
      #[cfg(target_os = "macos")]
      PlatformInner::Mac(mr) => mr.next_change().await,
      PlatformInner::Poll(poll) => poll.next_change().await,
    }
  }
}
