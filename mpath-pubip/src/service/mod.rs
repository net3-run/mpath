#[cfg(feature = "doh")]
use std::net::IpAddr;
use std::{
  cell::{Cell, RefCell},
  net::{Ipv4Addr, Ipv6Addr, SocketAddr},
  rc::Rc,
  time::{Duration, Instant},
};

use hio::{
  Either, select, spawn_local,
  sync::{AbortSource, Notify},
  time::timeout,
};
#[cfg(feature = "doh")]
use mpath_doh::{DohCfg, DohResolver};
use mpath_nat::NatType;

use crate::{
  builtin::{BUILTIN_STUN_V4_LI, BUILTIN_STUN_V6_LI, BuiltinStunSpec},
  deadline_after,
  error::{Error, Result},
  global::ReplicaTx,
  netmon::{NetChangeSource, PlatformNetMonitor},
  racer::{HedgedCfg, SourceHealth},
};

mod probe;
mod watch;

use probe::probe_once_core;
use watch::run_service_loop;

#[cfg(feature = "doh")]
use crate::builtin::{EASYTIER_TXT_V4, EASYTIER_TXT_V6};
#[cfg(all(feature = "dht", feature = "doh"))]
use crate::dht::client::DhtProber;

const GROUP_LOCAL_IFACE: u16 = 1;
#[cfg(feature = "doh")]
const GROUP_TXT_BASE: u16 = 250;
#[cfg(all(feature = "dht", feature = "doh"))]
const GROUP_DHT_BASE: u16 = 300;
const GROUP_CUSTOM_BASE: u16 = 500;
#[cfg(feature = "doh")]
const MAX_SOURCE_CNT: usize = 24;

/// Immutable dual-stack public IP and NAT posture snapshot produced by [`PubIpService`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PubIpSnapshot {
  pub v4: Option<Ipv4Addr>,
  pub v6: Option<Ipv6Addr>,
  pub v4_confirmed: bool,
  pub v6_confirmed: bool,
  pub nat_v4: NatType,
  pub nat_v6: NatType,
  pub stride_v4: i16,
  pub online: bool,
  pub version: u64,
  pub updated_at: Option<Instant>,
}

/// Configuration for [`PubIpService`] probing, consensus, refresh intervals, and debounce.
#[derive(Clone, Debug)]
pub struct PubIpCfg {
  pub refresh_interval: Duration,
  pub missing_family_interval: Duration,
  pub debounce_window: Duration,
  pub backoff_base: Duration,
  pub backoff_cap: Duration,
  pub probe_timeout: Duration,
  pub enable_doh: bool,
  pub enable_dht: bool,
  pub enable_mirror_cold_start: bool,
  pub enable_nat_classify: bool,
  #[cfg(feature = "doh")]
  pub doh_cfg: DohCfg,
  pub raced_cfg: HedgedCfg,
  pub stun_v4_li: Vec<SocketAddr>,
  pub stun_v6_li: Vec<SocketAddr>,
}

impl Default for PubIpCfg {
  fn default() -> Self {
    Self {
      refresh_interval: Duration::from_secs(300),
      missing_family_interval: Duration::from_secs(60),
      debounce_window: Duration::from_millis(350),
      backoff_base: Duration::from_secs(2),
      backoff_cap: Duration::from_secs(60),
      probe_timeout: Duration::from_millis(2800),
      enable_doh: cfg!(feature = "doh"),
      enable_dht: cfg!(all(feature = "dht", feature = "doh")),
      enable_mirror_cold_start: cfg!(feature = "mirror"),
      enable_nat_classify: true,
      #[cfg(feature = "doh")]
      doh_cfg: DohCfg::default(),
      raced_cfg: HedgedCfg::default(),
      stun_v4_li: Vec::new(),
      stun_v6_li: Vec::new(),
    }
  }
}

#[derive(Clone, Copy)]
struct StunSource {
  addr: SocketAddr,
  group_id: u16,
  prefer_cn: bool,
}

struct ServiceCore {
  cfg: PubIpCfg,
  #[cfg(feature = "doh")]
  doh: DohResolver,
  #[cfg(feature = "doh")]
  txt_done: Cell<bool>,
  #[cfg(feature = "doh")]
  txt_inflight: Cell<bool>,
  #[cfg(all(feature = "dht", feature = "doh"))]
  dht: DhtProber,
  snap: RefCell<PubIpSnapshot>,
  v4_source_li: RefCell<Vec<StunSource>>,
  v6_source_li: RefCell<Vec<StunSource>>,
  v4_health_li: RefCell<Vec<SourceHealth>>,
  v6_health_li: RefCell<Vec<SourceHealth>>,
  epoch: Instant,
  snap_notify: Notify,
  refresh_notify: Notify,
  pending_refresh: Cell<bool>,
  replica_tx_li: RefCell<Vec<ReplicaTx>>,
  bg_handle_cnt: Cell<usize>,
  stop: AbortSource,
}

impl ServiceCore {
  fn new(cfg: PubIpCfg) -> Self {
    #[cfg(feature = "doh")]
    let doh = DohResolver::new(cfg.doh_cfg.clone());
    let (v4_source_li, v4_health_li) = build_source_li(&cfg.stun_v4_li, false);
    let (v6_source_li, v6_health_li) = build_source_li(&cfg.stun_v6_li, true);

    Self {
      cfg,
      #[cfg(feature = "doh")]
      doh,
      #[cfg(feature = "doh")]
      txt_done: Cell::new(false),
      #[cfg(feature = "doh")]
      txt_inflight: Cell::new(false),
      #[cfg(all(feature = "dht", feature = "doh"))]
      dht: DhtProber::new(),
      snap: RefCell::new(PubIpSnapshot::default()),
      v4_source_li: RefCell::new(v4_source_li),
      v6_source_li: RefCell::new(v6_source_li),
      v4_health_li: RefCell::new(v4_health_li),
      v6_health_li: RefCell::new(v6_health_li),
      epoch: Instant::now(),
      snap_notify: Notify::new(),
      refresh_notify: Notify::new(),
      pending_refresh: Cell::new(false),
      replica_tx_li: RefCell::new(Vec::new()),
      bg_handle_cnt: Cell::new(0),
      stop: AbortSource::new(),
    }
  }

  #[inline]
  fn now_ns(&self) -> u64 {
    u64::try_from(self.epoch.elapsed().as_nanos()).unwrap_or(u64::MAX)
  }

  #[cfg(feature = "doh")]
  async fn augment_txt_stun(&self) {
    if !self.cfg.enable_doh
      || self.txt_done.get()
      || (!self.cfg.stun_v4_li.is_empty() && !self.cfg.stun_v6_li.is_empty())
    {
      return;
    }
    struct InflightGuard<'a>(&'a Cell<bool>);
    impl Drop for InflightGuard<'_> {
      fn drop(&mut self) {
        self.0.set(false);
      }
    }
    if self.txt_inflight.replace(true) {
      return;
    }
    let _guard = InflightGuard(&self.txt_inflight);

    let mut all_ok = true;
    if self.cfg.stun_v4_li.is_empty() {
      match self.doh.resolve_txt(EASYTIER_TXT_V4).await {
        Ok(txt_li) => self.ingest_txt_endpoint_li(&txt_li, false).await,
        Err(_) => all_ok = false,
      }
    }
    if self.cfg.stun_v6_li.is_empty() {
      match self.doh.resolve_txt(EASYTIER_TXT_V6).await {
        Ok(txt_li) => self.ingest_txt_endpoint_li(&txt_li, true).await,
        Err(_) => all_ok = false,
      }
    }
    if all_ok {
      self.txt_done.set(true);
    }
  }

  #[cfg(feature = "doh")]
  async fn ingest_txt_endpoint_li(&self, txt_li: &[String], v6: bool) {
    let src_ref = if v6 {
      &self.v6_source_li
    } else {
      &self.v4_source_li
    };
    let mut seq = 0u16;
    for line in txt_li {
      for token in line.split_whitespace() {
        if src_ref.borrow().len() >= MAX_SOURCE_CNT {
          return;
        }
        let Some((host, port)) = split_host_port(token, 3478) else {
          continue;
        };
        let group_id = GROUP_TXT_BASE.saturating_add(seq);
        if let Ok(ip) = host
          .trim_matches(|c| c == '[' || c == ']')
          .parse::<IpAddr>()
        {
          if ip.is_ipv6() == v6 {
            seq = seq.saturating_add(1);
            self.push_source(SocketAddr::new(ip, port), group_id, true);
          }
          continue;
        }
        let ip_li = if v6 {
          self.doh.resolve_aaaa(host).await.unwrap_or_default()
        } else {
          self.doh.resolve_a(host).await.unwrap_or_default()
        };
        for ip in ip_li.into_iter().take(1) {
          if ip.is_ipv6() == v6 {
            seq = seq.saturating_add(1);
            self.push_source(SocketAddr::new(ip, port), group_id, true);
          }
        }
      }
    }
  }

  #[cfg(feature = "doh")]
  fn push_source(&self, addr: SocketAddr, group_id: u16, prefer_cn: bool) {
    let (src_ref, h_ref) = if addr.is_ipv6() {
      (&self.v6_source_li, &self.v6_health_li)
    } else {
      (&self.v4_source_li, &self.v4_health_li)
    };
    let mut src_li = src_ref.borrow_mut();
    if src_li.iter().any(|s| s.addr == addr) || src_li.len() >= MAX_SOURCE_CNT {
      return;
    }
    src_li.push(StunSource {
      addr,
      group_id,
      prefer_cn,
    });
    h_ref
      .borrow_mut()
      .push(SourceHealth::new(group_id, 1, prefer_cn));
  }

  fn publish(&self, mut next: PubIpSnapshot) -> PubIpSnapshot {
    let prev = *self.snap.borrow();
    next.version = prev.version.saturating_add(1);
    next.updated_at = Some(Instant::now());
    *self.snap.borrow_mut() = next;
    self.snap_notify.notify_waiter_li();

    let mut tx_li = self.replica_tx_li.borrow_mut();
    tx_li.retain(|tx| !tx.is_closed());
    for tx in tx_li.iter() {
      let _ = tx.try_send(next);
    }
    next
  }
}

/// Thread-local public IPv4 + IPv6 discovery service featuring concurrent STUN +
/// DoH + BT Mainline DHT racing, quorum consensus, OS network change monitoring,
/// and periodic jittered refresh.
pub struct PubIpService {
  core: Rc<ServiceCore>,
  owns_bg: bool,
}

impl Clone for PubIpService {
  fn clone(&self) -> Self {
    if self.owns_bg {
      self
        .core
        .bg_handle_cnt
        .set(self.core.bg_handle_cnt.get().saturating_add(1));
    }
    Self {
      core: Rc::clone(&self.core),
      owns_bg: self.owns_bg,
    }
  }
}

impl Drop for PubIpService {
  fn drop(&mut self) {
    if self.owns_bg {
      let rem = self.core.bg_handle_cnt.get().saturating_sub(1);
      self.core.bg_handle_cnt.set(rem);
      if rem == 0 {
        self.core.stop.abort();
      }
    }
  }
}

impl PubIpService {
  /// Builds an on-demand service instance (without starting background tasks).
  #[must_use]
  pub fn new(cfg: PubIpCfg) -> Self {
    Self {
      core: Rc::new(ServiceCore::new(cfg)),
      owns_bg: false,
    }
  }

  /// Starts a background monitor + periodic refresh loop using the platform's
  /// native [`PlatformNetMonitor`] (`AF_NETLINK` / `PF_ROUTE` / `PollNetMonitor`).
  #[must_use]
  pub fn start(cfg: PubIpCfg) -> Self {
    let monitor = PlatformNetMonitor::open();
    Self::start_with_monitor(cfg, monitor)
  }

  /// Starts a background monitor + periodic refresh loop driven by a custom [`NetChangeSource`].
  #[must_use]
  pub fn start_with_monitor<M>(cfg: PubIpCfg, monitor: M) -> Self
  where
    M: NetChangeSource + 'static,
  {
    let svc = Self {
      core: Rc::new(ServiceCore::new(cfg)),
      owns_bg: true,
    };
    svc.core.bg_handle_cnt.set(1);
    let core = Rc::clone(&svc.core);
    spawn_local(async move {
      run_service_loop(core, monitor).await;
    })
    .detach();
    svc
  }

  /// Registers a cross-core SPSC channel receiving every updated [`PubIpSnapshot`].
  pub fn add_replica_tx(&self, tx: ReplicaTx) {
    let snap = self.snapshot();
    if snap.version > 0 {
      let _ = tx.try_send(snap);
    }
    self.core.replica_tx_li.borrow_mut().push(tx);
  }

  /// Latest cached snapshot without triggering network I/O.
  #[must_use]
  pub fn snapshot(&self) -> PubIpSnapshot {
    *self.core.snap.borrow()
  }

  /// Signals the background daemon to run an immediate refresh.
  pub fn trigger_refresh(&self) {
    // Latch the request so a trigger arriving while a probe is in flight is not
    // lost before the loop installs its waiter.
    self.core.pending_refresh.set(true);
    self.core.refresh_notify.notify_waiter_li();
  }

  /// Stops the background daemon loop explicitly.
  pub fn stop(&self) {
    self.core.stop.abort();
  }

  /// Waits until at least one non-initial probe completes (`version > 0`) or `dur` elapses.
  pub async fn wait_ready(&self, dur: Duration) -> Result<PubIpSnapshot> {
    let cur = self.snapshot();
    if cur.version > 0 {
      return Ok(cur);
    }
    let deadline = deadline_after(dur);
    loop {
      let cur = self.snapshot();
      if cur.version > 0 {
        return Ok(cur);
      }
      if self.core.stop.is_aborted() {
        return Err(Error::NoPublicIp);
      }
      let rem = deadline.saturating_duration_since(Instant::now());
      if rem.is_zero() {
        return Err(Error::Timeout);
      }
      if matches!(
        select(
          self.core.stop.aborted(),
          timeout(rem, self.core.snap_notify.notified()),
        )
        .await,
        Either::Left(())
      ) {
        return Err(Error::NoPublicIp);
      }
    }
  }

  /// Runs a full concurrent dual-stack public IPv4 + IPv6 probe immediately,
  /// updating and publishing the resulting [`PubIpSnapshot`].
  pub async fn probe_once(&self) -> PubIpSnapshot {
    probe_once_core(&self.core).await
  }
}

fn build_source_li(
  custom_li: &[SocketAddr],
  want_v6: bool,
) -> (Vec<StunSource>, Vec<SourceHealth>) {
  if !custom_li.is_empty() {
    let src_li: Vec<StunSource> = custom_li
      .iter()
      .copied()
      .enumerate()
      .filter(|(_, sa)| sa.is_ipv6() == want_v6)
      .map(|(i, addr)| StunSource {
        addr,
        group_id: GROUP_CUSTOM_BASE.saturating_add(u16::try_from(i).unwrap_or(u16::MAX)),
        prefer_cn: false,
      })
      .collect();
    let h_li = src_li
      .iter()
      .map(|s| SourceHealth::new(s.group_id, 1, s.prefer_cn))
      .collect();
    return (src_li, h_li);
  }

  let spec_li: &[BuiltinStunSpec] = if want_v6 {
    BUILTIN_STUN_V6_LI
  } else {
    BUILTIN_STUN_V4_LI
  };
  let src_li: Vec<StunSource> = spec_li
    .iter()
    .map(|s| StunSource {
      addr: s.addr,
      group_id: s.group_id,
      prefer_cn: s.is_cn,
    })
    .collect();
  let h_li = src_li
    .iter()
    .map(|s| SourceHealth::new(s.group_id, 1, s.prefer_cn))
    .collect();
  (src_li, h_li)
}

#[cfg(feature = "doh")]
fn split_host_port(token: &str, default_port: u16) -> Option<(&str, u16)> {
  if let Some(rest) = token.strip_prefix('[')
    && let Some((host, tail)) = rest.split_once(']')
  {
    let port = tail
      .strip_prefix(':')
      .and_then(|p| p.parse::<u16>().ok())
      .unwrap_or(default_port);
    return (!host.is_empty()).then_some((host, port));
  }
  if let Some((host, pstr)) = token.rsplit_once(':')
    && !host.contains(':')
    && let Ok(port) = pstr.parse::<u16>()
  {
    return (!host.is_empty()).then_some((host, port));
  }
  (!token.is_empty()).then_some((token, default_port))
}
