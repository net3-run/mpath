use std::{
  cell::RefCell,
  net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
  time::{Duration, Instant},
};

use log::debug;
use mpath_doh::DohResolver;
use qio::{
  buf::{LocalBuf, LocalBufMut},
  net::NetCore,
  time::timeout,
  try_current_driver,
  udp::UdpSock,
};

use crate::{
  addr::{IpFamily, is_cn_ipv6, is_public_ip},
  builtin::{BUILTIN_DHT_SEED_LI, DHT_BOOTSTRAP_HOST_LI},
  dht::{
    bencode::{DhtFindNodeResp, decode_find_node_resp, encode_find_node},
    mirror::cold_start_v6_dht_node_li,
  },
};

const MAX_TABLE_NODE: usize = 64;
const INIT_EWMA_US: u32 = 150_000;

/// Single tracked BitTorrent Mainline DHT router entry.
#[derive(Clone, Copy, Debug)]
pub struct DhtNodeEntry {
  pub addr: SocketAddr,
  pub group_id: u16,
  pub ewma_rtt_us: u32,
  pub ok_cnt: u32,
  pub is_cn_v6: bool,
}

impl DhtNodeEntry {
  fn new(addr: SocketAddr, group_id: u16) -> Self {
    let is_cn_v6 = matches!(addr.ip(), IpAddr::V6(v6) if is_cn_ipv6(v6));
    Self {
      addr,
      group_id,
      ewma_rtt_us: if is_cn_v6 { 30_000 } else { INIT_EWMA_US },
      ok_cnt: 0,
      is_cn_v6,
    }
  }
}

/// Bounded latency-ranked BitTorrent Mainline DHT BEP 32 / BEP 42 prober.
pub struct DhtProber {
  node_id: [u8; 20],
  v4_li: RefCell<Vec<DhtNodeEntry>>,
  v6_li: RefCell<Vec<DhtNodeEntry>>,
  bootstrapped: RefCell<bool>,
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
      bootstrapped: RefCell::new(false),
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
            u8::from(n.ok_cnt == 0),
            n.ewma_rtt_us,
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
    if *self.bootstrapped.borrow()
      && self.v6_li.borrow().len() >= 6
      && self.v4_li.borrow().len() >= 6
    {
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
    *self.bootstrapped.borrow_mut() = true;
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
    self.ensure_bootstrapped(doh).await;

    if family == IpFamily::V6 && enable_mirror_cold_start && self.v6_li.borrow().len() < 8 {
      let rem = budget.saturating_sub(start.elapsed());
      if rem > Duration::from_millis(400) {
        let cold_li = cold_start_v6_dht_node_li(doh, rem / 2).await;
        for (i, sa) in cold_li.into_iter().enumerate() {
          self.insert_node(sa, 900 + (i as u16));
        }
      }
    }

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
        && is_public_ip(ext.ip())
      {
        vote_li.push((ext.ip(), entry.group_id));
      }
      let next_raw = match family {
        IpFamily::V4 => &resp.node4_li,
        IpFamily::V6 => &resp.node6_li,
      };
      for &sa in next_raw {
        let gid = 1000u16
          + (u16::from(match sa.ip() {
            IpAddr::V4(v4) => v4.octets()[0],
            IpAddr::V6(v6) => u8::try_from(v6.segments()[0] & 0xFF).unwrap_or(0),
          }) % 500);
        self.insert_node(sa, gid);
        if hop1_li.len() < 8 && !seed_li.iter().any(|s| s.addr == sa) {
          hop1_li.push(DhtNodeEntry::new(sa, gid));
        }
      }
      // Cross-family seeding: an IPv4 DHT query with want=["n4","n6"] also discovers IPv6 routers!
      for &sa6 in &resp.node6_li {
        self.insert_node(sa6, 850);
      }
      for &sa4 in &resp.node4_li {
        self.insert_node(sa4, 860);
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
            && is_public_ip(ext.ip())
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
        u8::from(n.ok_cnt == 0),
        n.ewma_rtt_us,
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
      let clamped = rtt_us.clamp(1_000, 5_000_000);
      entry.ewma_rtt_us = if entry.ok_cnt == 0 {
        clamped
      } else {
        ((u64::from(entry.ewma_rtt_us) * 3 + u64::from(clamped)) / 4) as u32
      };
      entry.ok_cnt = entry.ok_cnt.saturating_add(1);
    }
  }

  async fn fanout_find_node(
    &self,
    family: IpFamily,
    target_li: &[DhtNodeEntry],
    wait: Duration,
  ) -> Vec<(DhtNodeEntry, u32, DhtFindNodeResp)> {
    let Some(driver) = try_current_driver() else {
      return Vec::new();
    };
    let core = NetCore::new(driver);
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
    let sent_at = Instant::now();

    for entry in target_li {
      let _ = sock
        .send_to(LocalBuf::copy_from_slice(&req_buf[..len]), entry.addr)
        .await;
    }

    let mut out = Vec::with_capacity(target_li.len());
    // One bit per queried node. A source may answer only once so a forged
    // replay cannot fill the vote list with duplicates or end the wait early.
    let mut answered_mask = 0u64;
    let deadline = Instant::now() + wait;
    while out.len() < target_li.len() {
      let rem = deadline.saturating_duration_since(Instant::now());
      if rem.is_zero() {
        break;
      }
      let buf = LocalBufMut::with_cap(2048);
      let Ok((res, buf)) = timeout(rem, sock.recv_from(buf)).await else {
        break;
      };
      let Ok((n, src)) = res else {
        break;
      };
      let Ok(resp) = decode_find_node_resp(&buf.as_slice()[..n], tx_id) else {
        continue;
      };
      let rtt_us = (sent_at.elapsed().as_micros() as u32).max(1);
      if let Some(idx) = target_li.iter().position(|e| e.addr == src) {
        let Some(bit) = 1u64.checked_shl(idx as u32) else {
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
