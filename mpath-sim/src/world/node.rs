use std::net::{Ipv4Addr, SocketAddr};

use ihash::{HashMap, HashMapExt};
use mpath_link::{LinkAddr, LinkKind};
use mpath_nat::NatType;

use super::{SimWorld, v4_link_addr};
use crate::{
  nat::SimNat,
  profile::{ChannelShaper, LinkProfile, SimLinkStat},
};

pub(super) struct SimNode {
  pub(super) pub_ip: Ipv4Addr,
  pub(super) priv_ip: Ipv4Addr,
  pub(super) nat: SimNat,
  pub(super) profile: LinkProfile,
  pub(super) per_flow_policer: bool,
  pub(super) shared_shaper: ChannelShaper,
  pub(super) flow_shaper: HashMap<(u16, SocketAddr), ChannelShaper>,
  pub(super) next_port: u16,
}

impl SimWorld {
  /// Registers a simulated node behind `nat` with `pub_ip` and shared link `profile`.
  pub fn add_node(&self, nat: NatType, pub_ip: Ipv4Addr, profile: LinkProfile) -> usize {
    self.add_node_with_nat(SimNat::new(nat, pub_ip), profile, false)
  }

  /// Registers a node with custom [`SimNat`] and optional per-5-tuple policer isolation.
  pub fn add_node_with_nat(
    &self,
    nat: SimNat,
    profile: LinkProfile,
    per_flow_policer: bool,
  ) -> usize {
    let mut inner = self.inner.borrow_mut();
    let id = inner.node_li.len();
    let priv_ip = Ipv4Addr::new(10, 0, ((id >> 8) & 0xFF) as u8, (id & 0xFF) as u8);
    let pub_ip = nat.pub_ip;
    inner.node_by_ip.insert(pub_ip, id);
    inner.node_li.push(SimNode {
      pub_ip,
      priv_ip,
      nat,
      profile,
      per_flow_policer,
      shared_shaper: ChannelShaper::new(profile),
      flow_shaper: HashMap::new(),
      next_port: 30000,
    });
    id
  }

  /// Returns external socket address for an open/cone node socket.
  #[must_use]
  pub fn node_pub_addr(&self, node_id: usize, kind: LinkKind, port: u16) -> LinkAddr {
    let ip = self
      .inner
      .borrow()
      .node_li
      .get(node_id)
      .map_or(Ipv4Addr::UNSPECIFIED, |node| node.pub_ip);
    v4_link_addr(kind, ip, port)
  }

  /// Replaces the shared traffic profile on `node_id` and its flow shapers.
  pub fn set_node_profile(&self, node_id: usize, profile: LinkProfile) {
    let mut inner = self.inner.borrow_mut();
    if let Some(node) = inner.node_li.get_mut(node_id) {
      node.profile = profile;
      node.shared_shaper.profile = profile;
      for s in node.flow_shaper.values_mut() {
        s.profile = profile;
      }
    }
  }

  /// Toggles total packet drop blackout on `node_id` cleanly.
  pub fn set_blackout(&self, node_id: usize, blackout: bool) {
    let mut inner = self.inner.borrow_mut();
    if let Some(node) = inner.node_li.get_mut(node_id) {
      node.profile.blackout = blackout;
      node.shared_shaper.profile.blackout = blackout;
      for s in node.flow_shaper.values_mut() {
        s.profile.blackout = blackout;
      }
    }
  }

  /// Simulates NAT rebinding / public IP roaming on `node_id`, flushing old NAT state.
  pub fn rebind_nat(&self, node_id: usize, new_pub_ip: Ipv4Addr) {
    let mut inner = self.inner.borrow_mut();
    let Some(old_ip) = inner.node_li.get(node_id).map(|node| node.pub_ip) else {
      return;
    };
    if inner.node_by_ip.get(&old_ip) == Some(&node_id) {
      inner.node_by_ip.remove(&old_ip);
    }
    inner.node_by_ip.insert(new_pub_ip, node_id);
    if let Some(node) = inner.node_li.get_mut(node_id) {
      node.pub_ip = new_pub_ip;
      node.nat.rebind(new_pub_ip);
    }
  }

  /// Aggregated link statistics for `node_id`.
  #[must_use]
  pub fn node_stat(&self, node_id: usize) -> SimLinkStat {
    fn add_stat(dst: &mut SimLinkStat, src: &SimLinkStat) {
      dst.tx_pkt += src.tx_pkt;
      dst.rx_pkt += src.rx_pkt;
      dst.tx_byte += src.tx_byte;
      dst.rx_byte += src.rx_byte;
      dst.drop_random += src.drop_random;
      dst.drop_queue += src.drop_queue;
      dst.drop_policer += src.drop_policer;
      dst.drop_nat += src.drop_nat;
      dst.drop_blocked += src.drop_blocked;
      dst.drop_blackout += src.drop_blackout;
      dst.drop_mtu += src.drop_mtu;
      dst.drop_codel += src.drop_codel;
      dst.mark_ecn += src.mark_ecn;
      dst.tcp_rto += src.tcp_rto;
      dst.reorder_pkt += src.reorder_pkt;
    }

    let inner = self.inner.borrow();
    let Some(node) = inner.node_li.get(node_id) else {
      return SimLinkStat::default();
    };
    let mut total = node.shared_shaper.stat;
    for s in node.flow_shaper.values() {
      add_stat(&mut total, &s.stat);
    }
    for sock in &inner.sock_li {
      if sock.node_id == node_id
        && let Some(shaper) = &sock.shaper
      {
        add_stat(&mut total, &shaper.stat);
      }
    }
    total
  }
}
