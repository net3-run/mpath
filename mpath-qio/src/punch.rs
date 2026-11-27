use std::{
  cell::Cell,
  io::Error as IoError,
  time::{Duration, Instant},
};

use mpath_core::Error as CoreError;
use mpath_link::{
  AsyncLink, Error as LinkError, LinkAddr, LinkId, LinkMeta, Result as LinkResult, RxMeta,
};
use mpath_punch::{Error as PunchError, PunchHost, Result as PunchResult};
use qio::time::{sleep, timeout};

use super::{
  slab::{LocalSlabPool, SlabPage},
  tcp::{TcpError, TcpLink},
  udp::QioUdpLink,
};

/// Static zero-vtable carrier enum uniting `qio` UDP and TCP links in one `QioMpConn`.
pub enum QioLink {
  Udp(QioUdpLink),
  Tcp(TcpLink),
}

impl AsyncLink<SlabPage> for QioLink {
  fn meta(&self) -> &LinkMeta {
    match self {
      Self::Udp(link) => link.meta(),
      Self::Tcp(link) => link.meta(),
    }
  }

  async fn send_to(&self, dst: &LinkAddr, buf: SlabPage) -> (LinkResult<usize>, SlabPage) {
    match self {
      Self::Udp(link) => link.send_to(dst, buf).await,
      Self::Tcp(link) => link.send_to(dst, buf).await,
    }
  }

  async fn recv_from(&self, buf: SlabPage) -> (LinkResult<(usize, LinkAddr)>, SlabPage) {
    match self {
      Self::Udp(link) => link.recv_from(buf).await,
      Self::Tcp(link) => link.recv_from(buf).await,
    }
  }

  async fn recv_meta_from(&self, buf: SlabPage) -> (LinkResult<RxMeta>, SlabPage) {
    match self {
      Self::Udp(link) => link.recv_meta_from(buf).await,
      Self::Tcp(link) => link.recv_meta_from(buf).await,
    }
  }

  fn try_send_to(&self, dst: &LinkAddr, buf: &[u8]) -> Option<LinkResult<usize>> {
    match self {
      Self::Udp(link) => link.try_send_to(dst, buf),
      Self::Tcp(_) => None,
    }
  }

  fn try_recv_from(&self, buf: &mut [u8]) -> Option<LinkResult<(usize, LinkAddr)>> {
    match self {
      Self::Udp(link) => link.try_recv_from(buf),
      Self::Tcp(_) => None,
    }
  }

  fn try_send_gso_vectored(
    &self,
    dst: &LinkAddr,
    seg_li: &[&[u8]],
    seg_len: u16,
  ) -> Option<LinkResult<usize>> {
    match self {
      Self::Udp(link) => link.try_send_gso_vectored(dst, seg_li, seg_len),
      Self::Tcp(_) => None,
    }
  }

  fn try_send_mmsg(&self, dst: &LinkAddr, pkt_li: &[&[u8]]) -> Option<LinkResult<usize>> {
    match self {
      Self::Udp(link) => link.try_send_mmsg(dst, pkt_li),
      Self::Tcp(_) => None,
    }
  }

  fn try_recv_mmsg(
    &self,
    buf_li: &mut [&mut [u8]],
    out_li: &mut [RxMeta],
  ) -> Option<LinkResult<usize>> {
    match self {
      Self::Udp(link) => link.try_recv_mmsg(buf_li, out_li),
      Self::Tcp(_) => None,
    }
  }

  fn gso_enabled(&self) -> bool {
    match self {
      Self::Udp(link) => link.gso_enabled(),
      Self::Tcp(_) => false,
    }
  }
}

/// Real `qio` reactor host executing pluggable `mpath-punch-*` strategies.
pub struct QioPunchHost {
  next_id: Cell<u32>,
  pool: LocalSlabPool,
}

impl Default for QioPunchHost {
  fn default() -> Self {
    Self::new()
  }
}

impl QioPunchHost {
  #[must_use]
  pub fn new() -> Self {
    Self {
      next_id: Cell::new(1),
      pool: LocalSlabPool::new(0),
    }
  }

  fn alloc_id(&self) -> LinkId {
    let id = self.next_id.get();
    self.next_id.set(id.wrapping_add(1).max(1));
    LinkId(id)
  }
}

fn map_core_err(err: CoreError) -> PunchError {
  match err {
    CoreError::Link(le) => PunchError::Link(le),
    CoreError::Io(io_err) => PunchError::Link(LinkError::Io(io_err)),
    CoreError::Timeout => PunchError::Timeout,
    other => PunchError::Link(LinkError::Io(IoError::other(other))),
  }
}

fn map_tcp_err(err: TcpError) -> PunchError {
  match err {
    TcpError::Io(io_err) => PunchError::Link(LinkError::Io(io_err)),
    TcpError::Link(le) => PunchError::Link(le),
  }
}

impl PunchHost for QioPunchHost {
  type Buf = SlabPage;
  type Link = QioLink;

  fn alloc_buf(&self) -> SlabPage {
    self.pool.take()
  }

  fn recycle_buf(&self, buf: SlabPage) {
    self.pool.put(buf);
  }

  async fn bind_udp(&self, local: &LinkAddr) -> PunchResult<Self::Link> {
    let sa = local.to_socket_addr()?;
    let link = QioUdpLink::bind_with_id(sa, self.alloc_id()).map_err(map_core_err)?;
    Ok(QioLink::Udp(link))
  }

  async fn bind_udp_pool(&self, local: &LinkAddr, cnt: usize) -> PunchResult<Vec<Self::Link>> {
    let sa = local.to_socket_addr()?;
    let pool = QioUdpLink::bind_pool(sa, cnt).map_err(map_core_err)?;
    Ok(pool.into_iter().map(QioLink::Udp).collect())
  }

  async fn tcp_sim_open(
    &self,
    local: &LinkAddr,
    remote: &LinkAddr,
    dur: Duration,
  ) -> PunchResult<Self::Link> {
    let local_sa = local.to_socket_addr()?;
    let remote_sa = remote.to_socket_addr()?;
    let id = self.alloc_id();
    let res = timeout(dur, TcpLink::connect_reuse(local_sa, remote_sa, id))
      .await
      .map_err(|_| PunchError::Timeout)?;
    let link = res.map_err(map_tcp_err)?;
    Ok(QioLink::Tcp(link))
  }

  async fn sleep(&self, dur: Duration) {
    sleep(dur).await;
  }

  fn now(&self) -> Instant {
    Instant::now()
  }

  fn set_ttl(&self, link: &Self::Link, ttl: u32) -> PunchResult<()> {
    match link {
      QioLink::Udp(udp) => udp.set_ttl(ttl).map_err(map_core_err),
      QioLink::Tcp(_) => Ok(()),
    }
  }
}
