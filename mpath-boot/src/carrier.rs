use mpath_link::AsyncLink;
use mpath_obfs::{ObfsKey, ObfsLink};
use mpath_punch::PunchHost;
use mpath_qio::{ObfsPunchHost, QioLink, QioPunchHost, QioUdpLink, SlabPage, TcpLink};

/// Carrier adapter parameterizing hole punching and transport setup over
/// either plain links ([`PlainCarrier`]) or `ihash`-obfuscated links ([`ObfsCarrier`]).
pub trait BootCarrier: Clone + 'static {
  type Link: AsyncLink<SlabPage> + 'static;
  type Host: PunchHost<Buf = SlabPage, Link = Self::Link>;

  fn make_host(&self) -> Self::Host;
  fn wrap_udp(&self, link: QioUdpLink) -> Self::Link;
  fn wrap_tcp(&self, link: TcpLink) -> Self::Link;
}

/// Standard unencrypted `QioLink` carrier used by `msync` and general callers.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlainCarrier;

impl BootCarrier for PlainCarrier {
  type Link = QioLink;
  type Host = QioPunchHost;

  fn make_host(&self) -> Self::Host {
    QioPunchHost::new()
  }

  fn wrap_udp(&self, link: QioUdpLink) -> Self::Link {
    QioLink::Udp(link)
  }

  fn wrap_tcp(&self, link: TcpLink) -> Self::Link {
    QioLink::Tcp(link)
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
  type Link = ObfsLink<QioLink, SlabPage>;
  type Host = ObfsPunchHost;

  fn make_host(&self) -> Self::Host {
    ObfsPunchHost::new(self.key, self.dir_client)
  }

  fn wrap_udp(&self, link: QioUdpLink) -> Self::Link {
    ObfsLink::new(QioLink::Udp(link), self.key, self.dir_client)
  }

  fn wrap_tcp(&self, link: TcpLink) -> Self::Link {
    ObfsLink::new(QioLink::Tcp(link), self.key, self.dir_client)
  }
}

/// Authenticated and encrypted directional AES-256-GCM carrier with per-socket
/// unique nonces and anti-replay protection, used for `msync` P2P/SSH data planes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AeadCarrier {
  key: ObfsKey,
  tx_key: [u8; 32],
  rx_key: [u8; 32],
  dir_client: bool,
}

impl AeadCarrier {
  /// Client-side directional AES-256-GCM carrier (`tx = c2s_key`, `rx = s2c_key`).
  #[must_use]
  pub fn client(sid_uuid: [u8; 16], c2s_key: [u8; 32], s2c_key: [u8; 32]) -> Self {
    Self {
      key: ObfsKey::from_uuid(sid_uuid),
      tx_key: c2s_key,
      rx_key: s2c_key,
      dir_client: true,
    }
  }

  /// Server-side directional AES-256-GCM carrier (`tx = s2c_key`, `rx = c2s_key`).
  #[must_use]
  pub fn server(sid_uuid: [u8; 16], c2s_key: [u8; 32], s2c_key: [u8; 32]) -> Self {
    Self {
      key: ObfsKey::from_uuid(sid_uuid),
      tx_key: s2c_key,
      rx_key: c2s_key,
      dir_client: false,
    }
  }
}

impl BootCarrier for AeadCarrier {
  type Link = ObfsLink<QioLink, SlabPage>;
  type Host = ObfsPunchHost;

  fn make_host(&self) -> Self::Host {
    ObfsPunchHost::new_aead256(self.key, self.tx_key, self.rx_key, self.dir_client)
  }

  fn wrap_udp(&self, link: QioUdpLink) -> Self::Link {
    ObfsLink::new_aead256(
      QioLink::Udp(link),
      self.key,
      self.tx_key,
      self.rx_key,
      self.dir_client,
    )
  }

  fn wrap_tcp(&self, link: TcpLink) -> Self::Link {
    ObfsLink::new_aead256(
      QioLink::Tcp(link),
      self.key,
      self.tx_key,
      self.rx_key,
      self.dir_client,
    )
  }
}
