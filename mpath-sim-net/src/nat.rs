use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use fastrand::Rng;
use ihash::{HashMap, HashMapExt, HashSet, HashSetExt};
use mpath_nat::NatType;

/// Stateful virtual 9-state NAT gateway routing outbound bindings and filtering inbound traffic.
#[derive(Debug)]
pub struct SimNat {
  pub nat: NatType,
  pub pub_ip: Ipv4Addr,
  pub stride: i16,
  pub port_min: u16,
  pub port_max: u16,
  next_port: u16,
  /// Cone / Open: `(is_tcp, internal_port) -> external_port`
  cone_ext_of: HashMap<(bool, u16), u16>,
  /// Sym: `(is_tcp, internal_port, dst_ip, dst_port) -> external_port`
  sym_ext_of: HashMap<(bool, u16, Ipv4Addr, u16), u16>,
  /// Reverse map: `(is_tcp, external_port) -> internal_port`
  rev_of: HashMap<(bool, u16), u16>,
  /// Allowed remote IPs (`Restricted`).
  allow_ip: HashSet<(bool, u16, Ipv4Addr)>,
  /// Allowed remote `(ip, port)` tuples (`PortRestricted`, `Sym*`, `SymUdpFirewall`).
  allow_tuple: HashSet<(bool, u16, Ipv4Addr, u16)>,
}

impl SimNat {
  #[must_use]
  pub fn new(nat: NatType, pub_ip: Ipv4Addr) -> Self {
    let stride = match nat {
      NatType::SymmetricEasyDec => -2,
      NatType::SymmetricEasyInc => 2,
      _ => 0,
    };
    Self {
      nat,
      pub_ip,
      stride,
      port_min: 40000,
      port_max: 40300,
      next_port: match nat {
        NatType::SymmetricEasyDec => 40250,
        _ => 40000,
      },
      cone_ext_of: HashMap::new(),
      sym_ext_of: HashMap::new(),
      rev_of: HashMap::new(),
      allow_ip: HashSet::new(),
      allow_tuple: HashSet::new(),
    }
  }

  /// Overrides ephemeral mapped port range (useful for narrowing or widening HardSym space).
  #[must_use]
  pub const fn with_port_range(mut self, port_min: u16, port_max: u16) -> Self {
    self.port_min = port_min;
    self.port_max = port_max;
    self.next_port = match self.nat {
      NatType::SymmetricEasyDec => port_max,
      _ => port_min,
    };
    self
  }

  fn alloc_ext_port(&mut self, is_tcp: bool, rng: &mut Rng) -> u16 {
    let span = self.port_max.saturating_sub(self.port_min).max(1);
    if self.nat == NatType::Symmetric {
      for _ in 0..64 {
        let cand = self.port_min.saturating_add(rng.u16(0..=span));
        if !self.rev_of.contains_key(&(is_tcp, cand)) {
          return cand;
        }
      }
    }
    for _ in 0..=span {
      let cand = self.next_port;
      let next = if self.stride < 0 {
        let step = self.stride.unsigned_abs();
        cand
          .checked_sub(step)
          .filter(|&p| p >= self.port_min)
          .unwrap_or(self.port_max)
      } else {
        let step = if self.stride > 0 {
          self.stride as u16
        } else {
          1
        };
        cand
          .checked_add(step)
          .filter(|&p| p <= self.port_max)
          .unwrap_or(self.port_min)
      };
      self.next_port = next;
      if !self.rev_of.contains_key(&(is_tcp, cand)) {
        return cand;
      }
    }
    self.port_min
  }

  /// Maps an outbound packet from `(internal_port, dst)` to the external `(pub_ip, ext_port)`.
  pub fn on_outbound(
    &mut self,
    internal_port: u16,
    is_tcp: bool,
    dst: SocketAddr,
    rng: &mut Rng,
  ) -> SocketAddr {
    let dst_ip = match dst.ip() {
      IpAddr::V4(ip) => ip,
      IpAddr::V6(_) => Ipv4Addr::UNSPECIFIED,
    };
    self.allow_ip.insert((is_tcp, internal_port, dst_ip));
    self
      .allow_tuple
      .insert((is_tcp, internal_port, dst_ip, dst.port()));

    let ext_port = if self.nat.is_open() {
      internal_port
    } else if self.nat.is_symmetric() {
      let key = (is_tcp, internal_port, dst_ip, dst.port());
      if let Some(&port) = self.sym_ext_of.get(&key) {
        port
      } else {
        let port = self.alloc_ext_port(is_tcp, rng);
        self.sym_ext_of.insert(key, port);
        self.rev_of.insert((is_tcp, port), internal_port);
        port
      }
    } else {
      let key = (is_tcp, internal_port);
      if let Some(&port) = self.cone_ext_of.get(&key) {
        port
      } else {
        let port = if matches!(self.nat, NatType::SymUdpFirewall) {
          internal_port
        } else {
          self.alloc_ext_port(is_tcp, rng)
        };
        self.cone_ext_of.insert(key, port);
        self.rev_of.insert((is_tcp, port), internal_port);
        port
      }
    };

    SocketAddr::new(IpAddr::V4(self.pub_ip), ext_port)
  }

  /// Resolves an inbound packet targeting `(pub_ip, ext_port)` from `src` to `internal_port`.
  #[must_use]
  pub fn on_inbound(&self, is_tcp: bool, src: SocketAddr, ext_port: u16) -> Option<u16> {
    let src_ip = match src.ip() {
      IpAddr::V4(ip) => ip,
      IpAddr::V6(_) => Ipv4Addr::UNSPECIFIED,
    };

    let internal_port = if self.nat.is_open() || matches!(self.nat, NatType::SymUdpFirewall) {
      ext_port
    } else {
      *self.rev_of.get(&(is_tcp, ext_port))?
    };

    let allowed = match self.nat {
      NatType::Unknown => false,
      NatType::OpenInternet | NatType::NoPat | NatType::FullCone => true,
      NatType::Restricted => self.allow_ip.contains(&(is_tcp, internal_port, src_ip)),
      NatType::PortRestricted
      | NatType::Symmetric
      | NatType::SymUdpFirewall
      | NatType::SymmetricEasyInc
      | NatType::SymmetricEasyDec => {
        self
          .allow_tuple
          .contains(&(is_tcp, internal_port, src_ip, src.port()))
      }
    };

    if allowed { Some(internal_port) } else { None }
  }

  /// Flushes all NAT port bindings and firewall allowlists (e.g. after IP rebind).
  pub fn rebind(&mut self, new_pub_ip: Ipv4Addr) {
    self.pub_ip = new_pub_ip;
    self.cone_ext_of.clear();
    self.sym_ext_of.clear();
    self.rev_of.clear();
    self.allow_ip.clear();
    self.allow_tuple.clear();
    self.next_port = match self.nat {
      NatType::SymmetricEasyDec => 40250.clamp(self.port_min, self.port_max),
      _ => self.port_min,
    };
  }

  /// Queries cone/open external port mapped for `internal_port`, if any.
  #[must_use]
  pub fn mapped_cone_addr(&self, is_tcp: bool, internal_port: u16) -> Option<SocketAddr> {
    let port = if self.nat.is_open() || matches!(self.nat, NatType::SymUdpFirewall) {
      internal_port
    } else {
      *self.cone_ext_of.get(&(is_tcp, internal_port))?
    };
    Some(SocketAddr::new(IpAddr::V4(self.pub_ip), port))
  }
}
