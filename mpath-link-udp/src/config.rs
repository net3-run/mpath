use mpath_link::{Error as LinkError, LinkAddr, LinkFactory, LinkId, Result as LinkResult};

use crate::{
  error::{Error, Result},
  link::UdpLink,
};

/// Max parallel local ports one pool may hold.
pub const PORT_CNT_MAX: usize = 64;

/// Upper target for `SO_SNDBUF`/`SO_RCVBUF`; the OS may cap lower, in which
/// case the effective value is queried back and served by
/// [`crate::MultiUdpPool::buf_size`].
pub const BUF_SIZE_MAX: usize = 8 << 20;

/// Lower target for the socket buffers when `buf_size` is set below it.
pub const BUF_SIZE_MIN: usize = 4 << 20;

/// Fallback `SO_SNDBUF`/`SO_RCVBUF` target when `buf_size` is left at 0.
pub const BUF_SIZE_DEFAULT: usize = BUF_SIZE_MAX;

/// Default upper bound for a single datagram payload (1500 - 28).
pub const MTU_HINT_DEFAULT: u16 = 1472;

/// Kernel cap `UDP_MAX_SEGMENTS` for one GSO send on Linux.
pub const GSO_MAX_SEG: u16 = 64;

/// Configuration of a multi-port parallel UDP pool.
#[derive(Clone, Debug)]
pub struct UdpConfig {
  /// Explicit local ports; takes priority over `port_base`/`port_cnt` and
  /// must hold at most [`PORT_CNT_MAX`] entries.
  pub port_li: Vec<u16>,
  /// First local port when `port_li` is empty; 0 means per-socket ephemeral.
  pub port_base: u16,
  /// Local port count in `1..=64` used when `port_li` is empty.
  pub port_cnt: u8,
  /// `SO_SNDBUF`/`SO_RCVBUF` target in bytes; 0 selects [`BUF_SIZE_DEFAULT`].
  pub buf_size: usize,
  /// Upper bound reported in [`mpath_link::LinkMeta::mtu`]; 0 selects
  /// [`MTU_HINT_DEFAULT`].
  pub mtu_hint: u16,
  /// Probe and use `UDP_SEGMENT` GSO where the kernel supports it.
  pub enable_gso: bool,
  /// Enable ECN: request `IP_RECVTOS`/`IPV6_RECVTCLASS` reporting on receive.
  pub ecn: bool,
}

impl Default for UdpConfig {
  fn default() -> Self {
    Self {
      port_li: Vec::new(),
      port_base: 0,
      port_cnt: 1,
      buf_size: BUF_SIZE_DEFAULT,
      mtu_hint: MTU_HINT_DEFAULT,
      enable_gso: true,
      ecn: true,
    }
  }
}

impl UdpConfig {
  /// Effective buffer target: `buf_size` clamped to `4..=8` MiB, or
  /// [`BUF_SIZE_DEFAULT`] when zero.
  #[must_use]
  pub fn buf_size_effective(&self) -> usize {
    if self.buf_size == 0 {
      return BUF_SIZE_DEFAULT;
    }
    self.buf_size.clamp(BUF_SIZE_MIN, BUF_SIZE_MAX)
  }

  /// Effective mtu hint: `mtu_hint` or [`MTU_HINT_DEFAULT`] when zero.
  #[must_use]
  pub const fn mtu_effective(&self) -> u16 {
    if self.mtu_hint == 0 {
      MTU_HINT_DEFAULT
    } else {
      self.mtu_hint
    }
  }

  /// Resolved local port list; validates the `1..=64` bound.
  pub fn port_resolved(&self) -> Result<Vec<u16>> {
    if self.port_li.is_empty() {
      let cnt = usize::from(self.port_cnt);
      if cnt == 0 || cnt > PORT_CNT_MAX {
        return Err(Error::PortCnt);
      }
      return Ok(
        (0..cnt)
          .map(|i| self.port_base.wrapping_add(i as u16))
          .collect(),
      );
    }
    if self.port_li.len() > PORT_CNT_MAX {
      return Err(Error::TooManyPort {
        max: PORT_CNT_MAX,
        got: self.port_li.len(),
      });
    }
    Ok(self.port_li.clone())
  }
}

impl LinkFactory for UdpConfig {
  type Link = UdpLink;

  /// Binds a pool on the family/port hinted by `local`. A non-zero
  /// `port_hint` overrides the configured base port.
  fn create(&self, id: LinkId, local: &LinkAddr) -> LinkResult<UdpLink> {
    if !local.kind.is_udp() {
      return Err(LinkError::Addr);
    }
    let mut cfg = self.clone();
    if local.port_hint != 0 {
      cfg.port_base = local.port_hint;
      cfg.port_li.clear();
    }
    UdpLink::bind(&cfg, id, local.kind).map_err(Error::into_link)
  }
}
