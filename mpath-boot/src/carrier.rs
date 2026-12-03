use std::{
  rc::Rc,
  time::{Duration, Instant},
};

use aes_gcm::{Aes256Gcm, aead::KeyInit};
use mpath_hio::{HioLink, HioPunchHost, HioUdpLink, ObfsPunchHost, SlabPage, TcpLink};
use mpath_link::{AsyncLink, LinkAddr};
use mpath_obfs::{ObfsKey, ObfsLink};
use mpath_punch::{PunchHost, Result as PunchResult};

/// Carrier adapter parameterizing hole punching and transport setup over
/// either plain links ([`PlainCarrier`]) or `ihash`-obfuscated links ([`ObfsCarrier`]).
pub trait BootCarrier: Clone + 'static {
  type Link: AsyncLink<SlabPage> + 'static;
  type Host: PunchHost<Buf = SlabPage, Link = Self::Link>;

  fn make_host(&self) -> Self::Host;
  fn wrap_udp(&self, link: HioUdpLink) -> Self::Link;
  fn wrap_tcp(&self, link: TcpLink) -> Self::Link;
}

/// Standard unencrypted `HioLink` carrier used by `msync` and general callers.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlainCarrier;

impl BootCarrier for PlainCarrier {
  type Link = HioLink;
  type Host = HioPunchHost;

  fn make_host(&self) -> Self::Host {
    HioPunchHost::new()
  }

  fn wrap_udp(&self, link: HioUdpLink) -> Self::Link {
    HioLink::Udp(link)
  }

  fn wrap_tcp(&self, link: TcpLink) -> Self::Link {
    HioLink::Tcp(link)
  }
}

/// Zero-encryption `ihash` obfuscated carrier used by `bbb` and shared-port mux sessions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObfsCarrier {
  key: ObfsKey,
  dir_client: bool,
}

impl ObfsCarrier {
  #[must_use]
  pub const fn client(key: ObfsKey) -> Self {
    Self {
      key,
      dir_client: true,
    }
  }

  #[must_use]
  pub const fn server(key: ObfsKey) -> Self {
    Self {
      key,
      dir_client: false,
    }
  }
}

impl BootCarrier for ObfsCarrier {
  type Link = ObfsLink<HioLink, SlabPage>;
  type Host = ObfsPunchHost;

  fn make_host(&self) -> Self::Host {
    ObfsPunchHost::new(self.key, self.dir_client)
  }

  fn wrap_udp(&self, link: HioUdpLink) -> Self::Link {
    ObfsLink::new(HioLink::Udp(link), self.key, self.dir_client)
  }

  fn wrap_tcp(&self, link: TcpLink) -> Self::Link {
    ObfsLink::new(HioLink::Tcp(link), self.key, self.dir_client)
  }
}

/// Authenticated and encrypted directional AES-256-GCM carrier with per-socket
/// unique nonces and anti-replay protection, used for `msync` P2P/SSH data planes.
///
/// The two key schedules are expanded once and shared by `Rc` with every punched
/// socket, so an 84-socket pool pays two AES key expansions instead of 168.
#[derive(Clone)]
pub struct AeadCarrier {
  key: ObfsKey,
  tx: Rc<Aes256Gcm>,
  rx: Rc<Aes256Gcm>,
  dir_client: bool,
}

impl AeadCarrier {
  /// Client-side directional AES-256-GCM carrier (`tx = c2s_key`, `rx = s2c_key`).
  #[must_use]
  pub fn client(sid_uuid: [u8; 16], c2s_key: [u8; 32], s2c_key: [u8; 32]) -> Self {
    Self::new(sid_uuid, c2s_key, s2c_key, true)
  }

  /// Server-side directional AES-256-GCM carrier (`tx = s2c_key`, `rx = c2s_key`).
  #[must_use]
  pub fn server(sid_uuid: [u8; 16], c2s_key: [u8; 32], s2c_key: [u8; 32]) -> Self {
    Self::new(sid_uuid, s2c_key, c2s_key, false)
  }

  fn new(sid_uuid: [u8; 16], tx_key: [u8; 32], rx_key: [u8; 32], dir_client: bool) -> Self {
    Self {
      key: ObfsKey::from_uuid(sid_uuid),
      tx: Rc::new(Aes256Gcm::new((&tx_key).into())),
      rx: Rc::new(Aes256Gcm::new((&rx_key).into())),
      dir_client,
    }
  }

  fn wrap(&self, link: HioLink) -> ObfsLink<HioLink, SlabPage> {
    ObfsLink::new_aead256_shared(
      link,
      self.key,
      Rc::clone(&self.tx),
      Rc::clone(&self.rx),
      self.dir_client,
    )
  }
}

/// [`PunchHost`] that wraps sockets with a carrier's already-expanded ciphers.
pub struct SharedAeadPunchHost {
  inner: HioPunchHost,
  carrier: AeadCarrier,
}

impl PunchHost for SharedAeadPunchHost {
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
    Ok(self.carrier.wrap(link))
  }

  async fn bind_udp_pool(&self, local: &LinkAddr, cnt: usize) -> PunchResult<Vec<Self::Link>> {
    let li = self.inner.bind_udp_pool(local, cnt).await?;
    Ok(li.into_iter().map(|link| self.carrier.wrap(link)).collect())
  }

  async fn tcp_sim_open(
    &self,
    local: &LinkAddr,
    remote: &LinkAddr,
    dur: Duration,
  ) -> PunchResult<Self::Link> {
    let link = self.inner.tcp_sim_open(local, remote, dur).await?;
    Ok(self.carrier.wrap(link))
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

impl BootCarrier for AeadCarrier {
  type Link = ObfsLink<HioLink, SlabPage>;
  type Host = SharedAeadPunchHost;

  fn make_host(&self) -> Self::Host {
    SharedAeadPunchHost {
      inner: HioPunchHost::new(),
      carrier: self.clone(),
    }
  }

  fn wrap_udp(&self, link: HioUdpLink) -> Self::Link {
    self.wrap(HioLink::Udp(link))
  }

  fn wrap_tcp(&self, link: TcpLink) -> Self::Link {
    self.wrap(HioLink::Tcp(link))
  }
}
