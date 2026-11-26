use mpath_link::{
  DatagramLink, Error as LinkError, LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta, LinkRecvMeta,
  PollFd, Result as LinkResult, RxSlot,
};

use crate::{
  config::{GSO_MAX_SEG, UdpConfig},
  error::{Error, Result},
  pool::MultiUdpPool,
};

/// Multi-port parallel UDP datagram link over a [`MultiUdpPool`].
///
/// Sends round-robin across the bound local ports; receives drain every
/// socket behind the same cursor. All trait methods are non-blocking: a full
/// send queue is `Error::Io(WouldBlock)`, an empty receive queue is
/// `Ok(None)`.
pub struct UdpLink {
  pool: MultiUdpPool,
  meta: LinkMeta,
}

impl UdpLink {
  /// Binds the pool described by `cfg` on the `LinkKind` family and builds
  /// the link meta from the effective kernel state.
  pub fn bind(cfg: &UdpConfig, id: LinkId, kind: LinkKind) -> Result<Self> {
    let pool = MultiUdpPool::bind(cfg, kind)?;
    let local = pool.local().ok_or(Error::Closed)?;
    let mut caps = LinkCaps::BATCH_SEND | LinkCaps::BATCH_RECV;
    if cfg.ecn {
      caps |= LinkCaps::ECN;
    }
    if matches!(kind, LinkKind::UdpV6 | LinkKind::UdpDual) {
      caps |= LinkCaps::IPV6;
    }
    if pool.gso_on() {
      caps |= LinkCaps::GSO;
    }
    let meta = LinkMeta {
      id,
      kind,
      caps,
      mtu: pool.mtu(),
      gso_max_seg: if pool.gso_on() { GSO_MAX_SEG } else { 1 },
      local: LinkAddr::from_socket_addr(local),
    };
    Ok(Self { pool, meta })
  }

  /// Underlying pool: fd list, effective buffer sizes, GSO state.
  #[must_use]
  pub const fn pool(&self) -> &MultiUdpPool {
    &self.pool
  }
}

impl DatagramLink for UdpLink {
  fn meta(&self) -> &LinkMeta {
    &self.meta
  }

  fn poll_fd(&self) -> Option<PollFd> {
    self.pool.fd_li().next()
  }

  fn try_send(&mut self, dst: &LinkAddr, pkt: &[u8]) -> LinkResult<usize> {
    self.pool.send(dst, pkt).map_err(Error::into_link)
  }

  fn try_send_batch(&mut self, dst: &LinkAddr, pkt_li: &[&[u8]]) -> LinkResult<usize> {
    self.pool.send_batch(dst, pkt_li).map_err(Error::into_link)
  }

  fn try_send_gso(&mut self, dst: &LinkAddr, buf: &[u8], seg_len: u16) -> LinkResult<usize> {
    if seg_len == 0 || usize::from(seg_len) > usize::from(self.meta.mtu) {
      return Err(LinkError::SegLen);
    }
    self
      .pool
      .send_gso(dst, buf, seg_len)
      .map_err(Error::into_link)
  }

  fn try_recv(&mut self, buf: &mut [u8]) -> LinkResult<Option<(usize, LinkAddr, LinkRecvMeta)>> {
    self.pool.recv(buf).map_err(Error::into_link)
  }

  fn try_recv_batch(&mut self, out: &mut [RxSlot<'_>]) -> LinkResult<usize> {
    self.pool.recv_batch(out).map_err(Error::into_link)
  }

  fn set_tos_ecn(&mut self, dscp_ecn: u8) -> LinkResult<()> {
    self.pool.set_tos_ecn(dscp_ecn).map_err(Error::into_link)
  }

  fn close(&mut self) {
    self.pool.close();
  }
}
