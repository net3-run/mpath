use std::time::{Duration, Instant};

use mpath_link::{LinkAddr, LinkCaps, LinkKind};

use crate::{
  config::MTU_MIN,
  error::{Error, Result},
  path::LinkPath,
  session::MpSession,
  wire::CAP_FEC,
};

/// Inputs of one path construction, grouped to keep `build_path` readable.
struct PathSpec {
  link_idx: u16,
  remote: LinkAddr,
  caps: LinkCaps,
  mtu_hint: u16,
  now: Instant,
}

impl MpSession {
  pub fn register_peer_addr(&mut self, addr: LinkAddr) {
    if let Some(idx) = self.known_peer_li.iter().position(|a| *a == addr) {
      self.known_peer_li.remove(idx);
    }
    self.known_peer_li.push(addr);
    let cap = self.cfg.path_max.saturating_mul(8).max(8);
    if self.known_peer_li.len() > cap {
      self.known_peer_li.remove(0);
    }
  }

  #[must_use]
  pub fn is_known_peer(&self, addr: LinkAddr) -> bool {
    self.known_peer_li.contains(&addr) || self.path_li.iter().any(|p| p.remote == addr)
  }

  pub fn add_path(&mut self, link_idx: u16, remote: LinkAddr, now: Instant) -> Result<usize> {
    self.add_path_with_caps(link_idx, remote, LinkCaps::NONE, now)
  }

  pub fn add_path_with_caps(
    &mut self,
    link_idx: u16,
    remote: LinkAddr,
    caps: LinkCaps,
    now: Instant,
  ) -> Result<usize> {
    self.add_path_with_meta(link_idx, remote, caps, self.cfg.mtu_base, now)
  }

  /// Appends one path. Returns `NoPath` when the table is full, even if a
  /// retired slot exists: taking a retired slot over is an explicit
  /// [`MpSession::add_path_at`] so callers re-bind their per-path link handles.
  pub fn add_path_with_meta(
    &mut self,
    link_idx: u16,
    remote: LinkAddr,
    caps: LinkCaps,
    mtu_hint: u16,
    now: Instant,
  ) -> Result<usize> {
    if self.path_li.len() >= self.cfg.path_max {
      return Err(Error::NoPath);
    }
    let id = self.path_li.len();
    let slot = self.alloc_slot();
    self.build_path(
      id,
      (slot, 0),
      PathSpec {
        link_idx,
        remote,
        caps,
        mtu_hint,
        now,
      },
    );
    Ok(id)
  }

  /// Replaces one slot retired by [`MpSession::retire_path`] with a new path.
  ///
  /// The replacement keeps the slot's wire id and sequence counter so the
  /// peer's `una`/SACK state and any copy still in flight stay valid. The
  /// caller must re-bind every per-path handle it keeps for `path_id` (socket,
  /// link, RX task): the id is *not* appended, it changes owner.
  #[expect(
    clippy::too_many_arguments,
    reason = "flat path setup arguments are intentional"
  )]
  pub fn add_path_at(
    &mut self,
    path_id: usize,
    link_idx: u16,
    remote: LinkAddr,
    caps: LinkCaps,
    mtu_hint: u16,
    now: Instant,
  ) -> Result<()> {
    let Some(path) = self.path_li.get(path_id) else {
      return Err(Error::NoPath);
    };
    if !path.retired {
      return Err(Error::NoPath);
    }
    let carried = (path.slot, path.seq);
    self.build_path(
      path_id,
      carried,
      PathSpec {
        link_idx,
        remote,
        caps,
        mtu_hint,
        now,
      },
    );
    Ok(())
  }

  fn build_path(&mut self, path_id: usize, carried: (u8, u32), spec: PathSpec) {
    let PathSpec {
      link_idx,
      remote,
      caps,
      mtu_hint,
      now,
    } = spec;
    let (slot, carried_seq) = carried;
    let is_ipv6 =
      caps.contains(LinkCaps::IPV6) || matches!(remote.kind, LinkKind::UdpV6 | LinkKind::TcpV6);
    let ceiling = self.cfg.mtu_ceiling(is_ipv6);
    let mtu = if caps.contains(LinkCaps::RELIABLE_STREAM) {
      if mtu_hint > 0 {
        self.cfg.mtu_clamped(mtu_hint).min(ceiling)
      } else {
        ceiling
      }
    } else {
      let family_base = if is_ipv6 { MTU_MIN } else { self.cfg.mtu_base };
      let base = self.cfg.mtu_clamped(family_base).min(ceiling);
      if mtu_hint > 0 {
        self.cfg.mtu_clamped(base.min(mtu_hint))
      } else {
        base
      }
    };
    self.register_peer_addr(remote);
    let now_ns = self.rel_ns(now);
    let mut path = LinkPath::new(link_idx, remote, slot, mtu, caps, &self.cfg, (now, now_ns));
    if !path.reliable {
      if let Some(mode) = self.cc_mode {
        path.lane[0].switch_mode(mode, now);
        path.lane[1].switch_mode(mode, now);
      }
      if (self.peer_cap_bits & CAP_FEC) != 0 {
        let _ = path.ensure_fec_dec();
      }
    }
    path.seq = carried_seq;
    if path_id < self.path_li.len() {
      self.path_li[path_id] = path;
    } else {
      self.path_li.push(path);
    }
  }

  /// Allocates the next free 7-bit wire slot, skipping slots of live paths.
  fn alloc_slot(&mut self) -> u8 {
    for _ in 0..=u8::MAX {
      let slot = self.next_slot & 0x7F;
      self.next_slot = (slot + 1) & 0x7F;
      if !self.path_li.iter().any(|p| !p.retired && p.slot == slot) {
        return slot;
      }
    }
    // Unreachable: at most `path_max` (<= 128) slots can be live at once.
    self.next_slot & 0x7F
  }

  #[must_use]
  pub fn path_cnt(&self) -> usize {
    self.path_li.len()
  }

  #[must_use]
  pub fn path_bind(&self, path_id: usize) -> Option<(u16, LinkAddr)> {
    self.path_li.get(path_id).map(|p| (p.link_idx, p.remote))
  }

  #[must_use]
  pub fn path_delivered(&self, path_id: usize) -> u64 {
    self.path_li.get(path_id).map_or(0, |p| p.delivered)
  }

  #[must_use]
  pub fn path_mtu(&self, path_id: usize) -> Option<u16> {
    self.path_li.get(path_id).map(|p| p.mtu)
  }

  #[must_use]
  pub fn path_srtt(&self, path_id: usize) -> Option<Duration> {
    self.path_li.get(path_id).map(|p| p.sensor.srtt())
  }

  #[must_use]
  pub fn path_rx_byte(&self, path_id: usize) -> u64 {
    self.path_li.get(path_id).map_or(0, |p| p.rcv.rx_byte)
  }
}
