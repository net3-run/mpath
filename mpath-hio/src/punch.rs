use std::{
  cell::Cell,
  io::Error as IoError,
  time::{Duration, Instant},
};

use bytes::BytesMut;
use hio::time::sleep;
use mpath_core::Error as CoreError;
use mpath_link::{
  AsyncLink, Error as LinkError, LinkAddr, LinkId, LinkMeta, Result as LinkResult, RxMeta,
};
use mpath_obfs::{ObfsKey, ObfsLink};
use mpath_punch::{Error as PunchError, PunchHost, Result as PunchResult};

use super::{
  slab::{LocalSlabPool, SlabPage},
  tcp::{TcpError, TcpLink},
  udp::HioUdpLink,
};

/// Static zero-vtable carrier enum uniting `hio` UDP and TCP links in one `HioMpConn`.
pub enum HioLink {
  Udp(HioUdpLink),
  Tcp(TcpLink),
}

impl AsyncLink<SlabPage> for HioLink {
  fn meta(&self) -> &LinkMeta {
    match self {
      Self::Udp(link) => link.meta(),
      Self::Tcp(link) => link.meta(),
    }
  }

  fn tx_headroom(&self) -> usize {
    match self {
      Self::Udp(link) => link.tx_headroom(),
      Self::Tcp(link) => <TcpLink as AsyncLink<SlabPage>>::tx_headroom(link),
    }
  }

  fn seal_tx_buf(&self, buf: &mut SlabPage) -> LinkResult<()> {
    match self {
      Self::Udp(link) => link.seal_tx_buf(buf),
      Self::Tcp(link) => <TcpLink as AsyncLink<SlabPage>>::seal_tx_buf(link, buf),
    }
  }

  async fn send_prepared_to(&self, dst: &LinkAddr, buf: SlabPage) -> (LinkResult<usize>, SlabPage) {
    match self {
      Self::Udp(link) => link.send_prepared_to(dst, buf).await,
      Self::Tcp(link) => link.send_prepared_to(dst, buf).await,
    }
  }

  fn try_send_prepared_to(&self, dst: &LinkAddr, buf: &[u8]) -> Option<LinkResult<usize>> {
    match self {
      Self::Udp(link) => link.try_send_prepared_to(dst, buf),
      Self::Tcp(_) => None,
    }
  }

  fn try_send_prepared_gso(
    &self,
    dst: &LinkAddr,
    seg_li: &[&[u8]],
    seg_len: u16,
  ) -> Option<LinkResult<usize>> {
    match self {
      Self::Udp(link) => link.try_send_prepared_gso(dst, seg_li, seg_len),
      Self::Tcp(_) => None,
    }
  }

  fn try_send_prepared_mmsg(&self, dst: &LinkAddr, pkt_li: &[&[u8]]) -> Option<LinkResult<usize>> {
    match self {
      Self::Udp(link) => link.try_send_prepared_mmsg(dst, pkt_li),
      Self::Tcp(_) => None,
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

  async fn recv_meta_bytes(&self, buf: BytesMut) -> (LinkResult<RxMeta>, BytesMut) {
    match self {
      Self::Udp(link) => link.recv_meta_bytes(buf).await,
      Self::Tcp(link) => <TcpLink as AsyncLink<SlabPage>>::recv_meta_bytes(link, buf).await,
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

/// Real `hio` reactor host executing pluggable `mpath-punch-*` strategies.
pub struct HioPunchHost {
  next_id: Cell<u32>,
  pool: LocalSlabPool,
}

impl Default for HioPunchHost {
  fn default() -> Self {
    Self::new()
  }
}

impl HioPunchHost {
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
    TcpError::Timeout => PunchError::Timeout,
  }
}

impl PunchHost for HioPunchHost {
  type Buf = SlabPage;
  type Link = HioLink;

  fn alloc_buf(&self) -> SlabPage {
    self.pool.take()
  }

  fn recycle_buf(&self, buf: SlabPage) {
    drop(buf);
  }

  async fn bind_udp(&self, local: &LinkAddr) -> PunchResult<Self::Link> {
    let sa = local.to_socket_addr()?;
    let link = HioUdpLink::bind_with_id(sa, self.alloc_id()).map_err(map_core_err)?;
    Ok(HioLink::Udp(link))
  }

  async fn bind_udp_pool(&self, local: &LinkAddr, cnt: usize) -> PunchResult<Vec<Self::Link>> {
    let sa = local.to_socket_addr()?;
    let pool = HioUdpLink::bind_pool(sa, cnt).map_err(map_core_err)?;
    Ok(pool.into_iter().map(HioLink::Udp).collect())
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
    let link = TcpLink::sim_open_reuse(local_sa, remote_sa, id, dur)
      .await
      .map_err(map_tcp_err)?;
    Ok(HioLink::Tcp(link))
  }

  async fn sleep(&self, dur: Duration) {
    sleep(dur).await;
  }

  fn now(&self) -> Instant {
    Instant::now()
  }

  fn set_ttl(&self, link: &Self::Link, ttl: u32) -> PunchResult<()> {
    match link {
      HioLink::Udp(udp) => udp.set_ttl(ttl).map_err(map_core_err),
      HioLink::Tcp(_) => Ok(()),
    }
  }
}

#[derive(Clone, Copy)]
enum ObfsHostMode {
  Ihash,
  Aes256Gcm { tx_key: [u8; 32], rx_key: [u8; 32] },
}

/// Obfuscated / AEAD [`PunchHost`] reusing [`HioPunchHost`], enabling every
/// `mpath-punch` strategy (`Cone`, `SymToCone`, `BothEasySym`, `TcpPuncher`)
/// to run transparently over [`ObfsLink`].
pub struct ObfsPunchHost {
  inner: HioPunchHost,
  key: ObfsKey,
  mode: ObfsHostMode,
  dir_client: bool,
}

impl ObfsPunchHost {
  #[must_use]
  pub fn new(key: ObfsKey, dir_client: bool) -> Self {
    Self {
      inner: HioPunchHost::new(),
      key,
      mode: ObfsHostMode::Ihash,
      dir_client,
    }
  }

  /// Creates an AES-256-GCM AEAD host using directional 256-bit keys and anti-replay.
  #[must_use]
  pub fn new_aead256(key: ObfsKey, tx_key: [u8; 32], rx_key: [u8; 32], dir_client: bool) -> Self {
    Self {
      inner: HioPunchHost::new(),
      key,
      mode: ObfsHostMode::Aes256Gcm { tx_key, rx_key },
      dir_client,
    }
  }

  fn wrap(&self, link: HioLink) -> ObfsLink<HioLink, SlabPage> {
    match self.mode {
      ObfsHostMode::Ihash => ObfsLink::new(link, self.key, self.dir_client),
      ObfsHostMode::Aes256Gcm { tx_key, rx_key } => {
        ObfsLink::new_aead256(link, self.key, tx_key, rx_key, self.dir_client)
      }
    }
  }
}

impl PunchHost for ObfsPunchHost {
  type Buf = SlabPage;
  type Link = ObfsLink<HioLink, SlabPage>;

  fn alloc_buf(&self) -> SlabPage {
    self.inner.alloc_buf()
  }

  fn recycle_buf(&self, buf: SlabPage) {
    self.inner.recycle_buf(buf);
  }

  async fn bind_udp(&self, local: &LinkAddr) -> PunchResult<Self::Link> {
    let link = self.inner.bind_udp(local).await?;
    Ok(self.wrap(link))
  }

  async fn bind_udp_pool(&self, local: &LinkAddr, cnt: usize) -> PunchResult<Vec<Self::Link>> {
    let li = self.inner.bind_udp_pool(local, cnt).await?;
    Ok(li.into_iter().map(|link| self.wrap(link)).collect())
  }

  async fn tcp_sim_open(
    &self,
    local: &LinkAddr,
    remote: &LinkAddr,
    dur: Duration,
  ) -> PunchResult<Self::Link> {
    let link = self.inner.tcp_sim_open(local, remote, dur).await?;
    Ok(self.wrap(link))
  }

  async fn sleep(&self, dur: Duration) {
    self.inner.sleep(dur).await;
  }

  fn now(&self) -> Instant {
    self.inner.now()
  }

  fn set_ttl(&self, link: &Self::Link, ttl: u32) -> PunchResult<()> {
    self.inner.set_ttl(link.inner(), ttl)
  }
}
