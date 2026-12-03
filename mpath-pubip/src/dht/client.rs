use std::{
  cell::{Cell, RefCell},
  net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
  time::{Duration, Instant},
};

use hio::{
  buf::{LocalBuf, LocalBufMut},
  net::try_current_net_core,
  time::timeout,
  udp::UdpSock,
};
use log::debug;
use mpath_doh::DohResolver;
use mpath_link::is_public_ip;
use mpath_nat::EwmaRtt;

#[cfg(feature = "mirror")]
use crate::dht::mirror::cold_start_v6_dht_node_li;
use crate::{
  addr::{IpFamily, is_cn_ipv6},
  builtin::{BUILTIN_DHT_SEED_LI, DHT_BOOTSTRAP_HOST_LI},
  deadline_after,
  dht::bencode::{DhtFindNodeResp, decode_find_node_resp, encode_find_node},
};

const MAX_TABLE_NODE: usize = 64;
const INIT_EWMA_US: u32 = 150_000;

fn ip_matches_family(ip: IpAddr, family: IpFamily) -> bool {
  match (family, ip) {
    (IpFamily::V4, IpAddr::V4(_)) | (IpFamily::V6, IpAddr::V6(_)) => is_public_ip(ip),
    _ => false,
  }
}

fn dht_group_id(ip: IpAddr) -> u16 {
  1000u16
    + u16::from(match ip {
      IpAddr::V4(v4) => v4.octets()[0],
      IpAddr::V6(v6) => (v6.segments()[0] & 0xFF) as u8,
    })
}

/// Single tracked BitTorrent Mainline DHT router entry.
#[derive(Clone, Copy, Debug)]
pub struct DhtNodeEntry {
  pub addr: SocketAddr,
  pub group_id: u16,
  pub rtt: EwmaRtt,
  pub is_cn_v6: bool,
}

impl DhtNodeEntry {
  fn new(addr: SocketAddr, group_id: u16) -> Self {
    let is_cn_v6 = matches!(addr.ip(), IpAddr::V6(v6) if is_cn_ipv6(v6));
    Self {
      addr,
      group_id,
      rtt: EwmaRtt::new(if is_cn_v6 { 30_000 } else { INIT_EWMA_US }),
      is_cn_v6,
    }
  }
}

/// Bounded latency-ranked BitTorrent Mainline DHT BEP 32 / BEP 42 prober.
pub struct DhtProber {
  node_id: [u8; 20],
  v4_li: RefCell<Vec<DhtNodeEntry>>,
  v6_li: RefCell<Vec<DhtNodeEntry>>,
  bootstrapped: Cell<bool>,
}

impl Default for DhtProber {
  fn default() -> Self {
    Self::new()
  }
}

impl DhtProber {
  #[must_use]
  pub fn new() -> Self {
    let mut node_id = [0u8; 20];
    fastrand::fill(&mut node_id);
    let me = Self {
      node_id,
      v4_li: RefCell::new(Vec::with_capacity(MAX_TABLE_NODE)),
      v6_li: RefCell::new(Vec::with_capacity(MAX_TABLE_NODE)),
      bootstrapped: Cell::new(false),
    };
    for seed in BUILTIN_DHT_SEED_LI {
      me.insert_node(seed.addr, seed.group_id);
    }
    me
  }

  /// Inserts a candidate DHT node into the appropriate IPv4 or IPv6 routing table.
  pub fn insert_node(&self, addr: SocketAddr, group_id: u16) {
    if addr.port() == 0 || !is_public_ip(addr.ip()) {
      return;
    }
    let table_ref = if addr.is_ipv6() {
      &self.v6_li
    } else {
      &self.v4_li
    };
    let mut table = table_ref.borrow_mut();
    if table.iter().any(|n| n.addr == addr) {
      return;
    }
    if table.len() >= MAX_TABLE_NODE {
      // Evict worst-ranked non-CN node without live hits.
      if let Some(pos) = table
        .iter()
        .enumerate()
        .max_by_key(|(_, n)| {
          (
            u8::from(!n.is_cn_v6),
            u8::from(n.rtt.ok_cnt == 0),
            n.rtt.ewma_rtt_us,
          )
        })
        .map(|(i, _)| i)
      {
        table.swap_remove(pos);
      }
    }
    table.push(DhtNodeEntry::new(addr, group_id));
  }

  /// Bootstraps live DHT seed IPs via DoH (AliDNS/DNSPod/CF) once or when table is sparse.
  pub async fn ensure_bootstrapped(&self, doh: &DohResolver) {
    if self.bootstrapped.get() && self.v6_li.borrow().len() >= 6 && self.v4_li.borrow().len() >= 6 {
      return;
    }
    for &(host, port, gid) in DHT_BOOTSTRAP_HOST_LI {
      let (v6_li, v4_li) = doh.resolve_dual(host).await;
      for ip in v6_li {
        self.insert_node(SocketAddr::new(ip, port), gid);
      }
      for ip in v4_li {
        self.insert_node(SocketAddr::new(ip, port), gid);
      }
    }
    self.bootstrapped.set(true);
  }

  /// Probes BT Mainline DHT for `family`, returning BEP 42 reflected `(ip, group_id)` votes.
  ///
  /// Also performs a 1-hop `find_node` (`"want": ["n4", "n6"]`) traversal into returned
  /// `nodes`/`nodes6` so independent live nodes corroborate our public IP even when an
  /// initial bootstrap router omits BEP 42 `"ip"`.
  pub async fn probe_family(
    &self,
    family: IpFamily,
    doh: &DohResolver,
    enable_mirror_cold_start: bool,
    budget: Duration,
  ) -> Vec<(IpAddr, u16)> {
    let start = Instant::now();
    let _ = timeout(budget / 3, self.ensure_bootstrapped(doh)).await;

    #[cfg(feature = "mirror")]
    if family == IpFamily::V6 && enable_mirror_cold_start && self.v6_li.borrow().len() < 8 {
      let rem = budget.saturating_sub(start.elapsed());
      if rem > Duration::from_millis(400) {
        let cold_li = cold_start_v6_dht_node_li(doh, rem / 2).await;
        for (i, sa) in cold_li.into_iter().enumerate() {
          let gid = 900u16.saturating_add(u16::try_from(i).unwrap_or(0));
          self.insert_node(sa, gid);
        }
      }
    }
    #[cfg(not(feature = "mirror"))]
    let _ = enable_mirror_cold_start;

    let seed_li = self.pick_top(family, 6);
    if seed_li.is_empty() {
      return Vec::new();
    }

    let rem = budget.saturating_sub(start.elapsed());
    if rem.is_zero() {
      return Vec::new();
    }
    let hop0 = self
      .fanout_find_node(family, &seed_li, rem.min(Duration::from_millis(1200)))
      .await;
    let mut vote_li: Vec<(IpAddr, u16)> = Vec::new();
    let mut hop1_li: Vec<DhtNodeEntry> = Vec::new();

    for (entry, rtt_us, resp) in hop0 {
      self.record_rtt(entry.addr, rtt_us);
      if let Some(ext) = resp.reflected_ip
        && ip_matches_family(ext.ip(), family)
      {
        vote_li.push((ext.ip(), entry.group_id));
      }
      let (next_raw, cross_raw) = match family {
        IpFamily::V4 => (&resp.node4_li, &resp.node6_li),
        IpFamily::V6 => (&resp.node6_li, &resp.node4_li),
      };
      for &sa in next_raw {
        if sa.port() == 0 || !is_public_ip(sa.ip()) {
          continue;
        }
        let gid = dht_group_id(sa.ip());
        self.insert_node(sa, gid);
        if hop1_li.len() < 8
          && !seed_li.iter().any(|s| s.addr == sa)
          && !hop1_li.iter().any(|h| h.addr == sa)
        {
          hop1_li.push(DhtNodeEntry::new(sa, gid));
        }
      }
      // Cross-family seeding: a DHT query with want=["n4","n6"] also discovers the other family.
      for &sa in cross_raw {
        self.insert_node(sa, dht_group_id(sa.ip()));
      }
    }

    if vote_li.len() < 2 && !hop1_li.is_empty() {
      // Prioritize domestic China IPv6 peers for sub-30ms response in hop 1.
      hop1_li.sort_by_key(|n| u8::from(!n.is_cn_v6));
      let rem2 = budget.saturating_sub(start.elapsed());
      if rem2 > Duration::from_millis(150) {
        let hop1 = self
          .fanout_find_node(family, &hop1_li, rem2.min(Duration::from_millis(900)))
          .await;
        for (entry, rtt_us, resp) in hop1 {
          self.record_rtt(entry.addr, rtt_us);
          if let Some(ext) = resp.reflected_ip
            && ip_matches_family(ext.ip(), family)
          {
            vote_li.push((ext.ip(), entry.group_id));
          }
        }
      }
    }

    vote_li
  }

  fn pick_top(&self, family: IpFamily, cnt: usize) -> Vec<DhtNodeEntry> {
    let table_ref = match family {
      IpFamily::V4 => &self.v4_li,
      IpFamily::V6 => &self.v6_li,
    };
    let mut copy: Vec<DhtNodeEntry> = table_ref.borrow().clone();
    copy.sort_by_key(|n| {
      (
        u8::from(!n.is_cn_v6),
        u8::from(n.rtt.ok_cnt == 0),
        n.rtt.ewma_rtt_us,
      )
    });
    copy.truncate(cnt);
    copy
  }

  fn record_rtt(&self, addr: SocketAddr, rtt_us: u32) {
    let table_ref = if addr.is_ipv6() {
      &self.v6_li
    } else {
      &self.v4_li
    };
    if let Some(entry) = table_ref.borrow_mut().iter_mut().find(|n| n.addr == addr) {
      entry.rtt.record_ok(rtt_us);
    }
  }

  async fn fanout_find_node(
    &self,
    family: IpFamily,
    target_li: &[DhtNodeEntry],
    wait: Duration,
  ) -> Vec<(DhtNodeEntry, u32, DhtFindNodeResp)> {
    let Some(core) = try_current_net_core() else {
      return Vec::new();
    };
    let bind_sa = match family {
      IpFamily::V4 => SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0),
      IpFamily::V6 => SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0),
    };
    let Ok(sock) = UdpSock::bind(core, bind_sa) else {
      return Vec::new();
    };

    let mut req_buf = [0u8; 128];
    let mut tx_id = [0u8; 2];
    fastrand::fill(&mut tx_id);
    let mut target_id = [0u8; 20];
    fastrand::fill(&mut target_id);
    let len = encode_find_node(&mut req_buf, tx_id, &self.node_id, &target_id);
    let pkt = LocalBuf::copy_from_slice(&req_buf[..len]);
    let sent_at = Instant::now();

    let mut sent_cnt = 0usize;
    for entry in target_li {
      if sock.send_to(pkt.clone(), entry.addr).await.0.is_ok() {
        sent_cnt += 1;
      }
    }
    if sent_cnt == 0 {
      let _ = sock.close().await;
      return Vec::new();
    }

    let mut out = Vec::with_capacity(sent_cnt);
    // One bit per queried node. A source may answer only once so a forged
    // replay cannot fill the vote list with duplicates or end the wait early.
    let mut answered_mask = 0u64;
    let mut buf = LocalBufMut::with_cap(2048);
    let deadline = deadline_after(wait);
    while out.len() < sent_cnt {
      let rem = deadline.saturating_duration_since(Instant::now());
      if rem.is_zero() {
        break;
      }
      buf.clear();
      let Ok((res, returned)) = timeout(rem, sock.recv_from(buf)).await else {
        break;
      };
      buf = returned;
      let Ok((n, src)) = res else {
        break;
      };
      let Some(pkt_slice) = buf.as_slice().get(..n) else {
        continue;
      };
      let Ok(resp) = decode_find_node_resp(pkt_slice, tx_id) else {
        continue;
      };
      let rtt_us = u32::try_from(sent_at.elapsed().as_micros())
        .unwrap_or(u32::MAX)
        .max(1);
      if let Some(idx) = target_li.iter().position(|e| e.addr == src) {
        let Some(bit) = u32::try_from(idx).ok().and_then(|s| 1u64.checked_shl(s)) else {
          continue;
        };
        if answered_mask & bit != 0 {
          continue;
        }
        answered_mask |= bit;
        let entry = &target_li[idx];
        debug!(
          "dht {:?} reply from {src} in {}ms (ip={:?})",
          family,
          rtt_us / 1000,
          resp.reflected_ip
        );
        out.push((*entry, rtt_us, resp));
      }
    }

    let _ = sock.close().await;
    out
  }
}
