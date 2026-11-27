use std::{
  cell::{Cell, RefCell},
  future::poll_fn,
  net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
  pin::pin,
  rc::Rc,
  task::Poll,
  time::{Duration, Instant},
};

use log::{debug, warn};
use mpath_doh::{DohCfg, DohResolver};
use mpath_nat::NatType;
use qio::{
  Either, select, spawn_local,
  sync::{AbortSource, Notify},
  time::{sleep, timeout},
};

use crate::{
  addr::{IpFamily, is_public_ipv4, is_public_ipv6, scan_local_iface_li},
  builtin::{BUILTIN_STUN_V4_LI, BUILTIN_STUN_V6_LI, EASYTIER_TXT_V4, EASYTIER_TXT_V6},
  dht::client::DhtProber,
  error::{Error, Result},
  global::ReplicaTx,
  netmon::{NetChangeKind, NetChangeSource, PlatformNetMonitor},
  racer::{ConsensusTally, HedgedCfg, ProbeVote, SourceHealth, race_for_quorum},
  stun::{classify_nat, probe_stun_ephemeral},
};

const GROUP_LOCAL_IFACE: u16 = 1;
const GROUP_DHT_BASE: u16 = 300;
const GROUP_CUSTOM_BASE: u16 = 500;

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
      enable_doh: true,
      enable_dht: true,
      enable_mirror_cold_start: true,
      enable_nat_classify: true,
      doh_cfg: DohCfg::default(),
      raced_cfg: HedgedCfg::default(),
      stun_v4_li: Vec::new(),
      stun_v6_li: Vec::new(),
    }
  }
}

#[derive(Clone)]
struct StunSource {
  addr: SocketAddr,
  group_id: u16,
  prefer_cn: bool,
}

struct ServiceCore {
  cfg: PubIpCfg,
  doh: DohResolver,
  dht: DhtProber,
  snap: RefCell<PubIpSnapshot>,
  v4_source_li: RefCell<Vec<StunSource>>,
  v6_source_li: RefCell<Vec<StunSource>>,
  v4_health_li: RefCell<Vec<SourceHealth>>,
  v6_health_li: RefCell<Vec<SourceHealth>>,
  epoch: Instant,
  snap_notify: Notify,
  refresh_notify: Notify,
  replica_tx_li: RefCell<Vec<ReplicaTx>>,
  bg_handle_cnt: Cell<usize>,
  stop: AbortSource,
}

impl ServiceCore {
  fn new(cfg: PubIpCfg) -> Self {
    let doh = DohResolver::new(cfg.doh_cfg.clone());
    let (v4_source_li, v4_health_li) = build_source_li(&cfg.stun_v4_li, false);
    let (v6_source_li, v6_health_li) = build_source_li(&cfg.stun_v6_li, true);

    Self {
      cfg,
      doh,
      dht: DhtProber::new(),
      snap: RefCell::new(PubIpSnapshot::default()),
      v4_source_li: RefCell::new(v4_source_li),
      v6_source_li: RefCell::new(v6_source_li),
      v4_health_li: RefCell::new(v4_health_li),
      v6_health_li: RefCell::new(v6_health_li),
      epoch: Instant::now(),
      snap_notify: Notify::new(),
      refresh_notify: Notify::new(),
      replica_tx_li: RefCell::new(Vec::new()),
      bg_handle_cnt: Cell::new(0),
      stop: AbortSource::new(),
    }
  }

  #[inline]
  fn now_ns(&self) -> u64 {
    self.epoch.elapsed().as_nanos() as u64
  }

  async fn augment_txt_stun(&self) {
    if !self.cfg.enable_doh || (!self.cfg.stun_v4_li.is_empty() && !self.cfg.stun_v6_li.is_empty())
    {
      return;
    }
    if self.cfg.stun_v4_li.is_empty()
      && let Ok(txt_li) = self.doh.resolve_txt(EASYTIER_TXT_V4).await
    {
      self.ingest_txt_endpoint_li(&txt_li, false).await;
    }
    if self.cfg.stun_v6_li.is_empty()
      && let Ok(txt_li) = self.doh.resolve_txt(EASYTIER_TXT_V6).await
    {
      self.ingest_txt_endpoint_li(&txt_li, true).await;
    }
  }

  async fn ingest_txt_endpoint_li(&self, txt_li: &[String], v6: bool) {
    let mut seq = 0u16;
    for line in txt_li {
      for token in line.split_whitespace() {
        let Some((host, port)) = split_host_port(token, 3478) else {
          continue;
        };
        let group_id = 200u16.saturating_add(seq);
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

  fn push_source(&self, addr: SocketAddr, group_id: u16, prefer_cn: bool) {
    let (src_ref, h_ref) = if addr.is_ipv6() {
      (&self.v6_source_li, &self.v6_health_li)
    } else {
      (&self.v4_source_li, &self.v4_health_li)
    };
    let mut src_li = src_ref.borrow_mut();
    if src_li.iter().any(|s| s.addr == addr) || src_li.len() >= 24 {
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

  fn publish(&self, mut next: PubIpSnapshot) {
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
    let _ = tx.try_send(self.snapshot());
    self.core.replica_tx_li.borrow_mut().push(tx);
  }

  /// Latest cached snapshot without triggering network I/O.
  #[must_use]
  pub fn snapshot(&self) -> PubIpSnapshot {
    *self.core.snap.borrow()
  }

  /// Signals the background daemon to run an immediate refresh.
  pub fn trigger_refresh(&self) {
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
    let deadline = Instant::now() + dur;
    loop {
      let cur = self.snapshot();
      if cur.version > 0 {
        return Ok(cur);
      }
      let rem = deadline.saturating_duration_since(Instant::now());
      if rem.is_zero() {
        return Err(Error::Timeout);
      }
      let _ = timeout(rem, self.core.snap_notify.notified()).await;
    }
  }

  /// Runs a full concurrent dual-stack public IPv4 + IPv6 probe immediately,
  /// updating and publishing the resulting [`PubIpSnapshot`].
  pub async fn probe_once(&self) -> PubIpSnapshot {
    probe_once_core(&self.core).await
  }
}

async fn probe_once_core(core: &Rc<ServiceCore>) -> PubIpSnapshot {
  let local = scan_local_iface_li();
  if !local.has_non_loopback_up {
    let offline = PubIpSnapshot {
      online: false,
      ..*core.snap.borrow()
    };
    core.publish(offline);
    return offline;
  }

  // Augment STUN pool dynamically via TXT records on first warm run without blocking lane launch.
  let core_txt = Rc::clone(core);
  spawn_local(async move {
    core_txt.augment_txt_stun().await;
  })
  .detach();

  struct LaneV4 {
    ip: Option<Ipv4Addr>,
    confirmed: bool,
    nat: NatType,
    stride: i16,
  }
  struct LaneV6 {
    ip: Option<Ipv6Addr>,
    confirmed: bool,
    nat: NatType,
  }

  let v4_out: Rc<RefCell<Option<LaneV4>>> = Rc::new(RefCell::new(None));
  let v6_out: Rc<RefCell<Option<LaneV6>>> = Rc::new(RefCell::new(None));
  let done_cnt = Rc::new(RefCell::new(0u8));
  let wake = Rc::new(Notify::new());

  // Launch IPv4 and IPv6 discovery lanes concurrently so dead IPv6 never stalls IPv4 or vice versa!
  {
    let c = Rc::clone(core);
    let slot = Rc::clone(&v4_out);
    let d = Rc::clone(&done_cnt);
    let w = Rc::clone(&wake);
    let local_v4 = local.public_v4_li.clone();
    spawn_local(async move {
      let (ip, confirmed, nat, stride) = probe_v4_lane(&c, &local_v4).await;
      *slot.borrow_mut() = Some(LaneV4 {
        ip,
        confirmed,
        nat,
        stride,
      });
      *d.borrow_mut() += 1;
      w.notify_waiter_li();
    })
    .detach();
  }

  {
    let c = Rc::clone(core);
    let slot = Rc::clone(&v6_out);
    let d = Rc::clone(&done_cnt);
    let w = Rc::clone(&wake);
    let local_v6 = local.public_v6_li.clone();
    spawn_local(async move {
      let (ip, confirmed, nat) = probe_v6_lane(&c, &local_v6).await;
      *slot.borrow_mut() = Some(LaneV6 { ip, confirmed, nat });
      *d.borrow_mut() += 1;
      w.notify_waiter_li();
    })
    .detach();
  }

  let wait_both = async {
    while *done_cnt.borrow() < 2 {
      wake.notified().await;
    }
  };
  let _ = timeout(
    core
      .cfg
      .probe_timeout
      .saturating_add(Duration::from_millis(800)),
    wait_both,
  )
  .await;

  let l4 = v4_out.borrow_mut().take();
  let l6 = v6_out.borrow_mut().take();

  let snap = PubIpSnapshot {
    v4: l4.as_ref().and_then(|x| x.ip),
    v6: l6.as_ref().and_then(|x| x.ip),
    v4_confirmed: l4.as_ref().is_some_and(|x| x.confirmed),
    v6_confirmed: l6.as_ref().is_some_and(|x| x.confirmed),
    nat_v4: l4.as_ref().map_or(NatType::Unknown, |x| x.nat),
    nat_v6: l6.as_ref().map_or(NatType::Unknown, |x| x.nat),
    stride_v4: l4.as_ref().map_or(0, |x| x.stride),
    online: true,
    version: 0,
    updated_at: None,
  };
  core.publish(snap);
  core.snap.borrow().to_owned()
}

async fn race_family_quorum(
  core: &Rc<ServiceCore>,
  family: IpFamily,
  local_ip_li: &[IpAddr],
) -> (Option<IpAddr>, bool, Vec<SocketAddr>) {
  let tally = RefCell::new(ConsensusTally::new(2, 2));
  for &ip in local_ip_li {
    let _ = tally.borrow_mut().record(ip, GROUP_LOCAL_IFACE, 2);
  }

  let (health_ref, custom_empty, cold_start) = match family {
    IpFamily::V4 => (&core.v4_health_li, core.cfg.stun_v4_li.is_empty(), false),
    IpFamily::V6 => (
      &core.v6_health_li,
      core.cfg.stun_v6_li.is_empty(),
      core.cfg.enable_mirror_cold_start,
    ),
  };

  let dht_enabled = core.cfg.enable_dht && custom_empty;
  type DhtVoteSlot = Rc<RefCell<Option<Vec<(IpAddr, u16)>>>>;
  let dht_vote_li: DhtVoteSlot = Rc::new(RefCell::new(None));
  let dht_done = Rc::new(Notify::new());

  if dht_enabled {
    let core_c = Rc::clone(core);
    let vote_slot_c = Rc::clone(&dht_vote_li);
    let done_c = Rc::clone(&dht_done);
    let budget = core.cfg.raced_cfg.total_timeout;
    spawn_local(async move {
      let li = core_c
        .dht
        .probe_family(family, &core_c.doh, cold_start, budget)
        .await;
      *vote_slot_c.borrow_mut() = Some(li);
      done_c.notify_one();
    })
    .detach();
  }

  let core_snap = Rc::clone(core);
  let attempt_dur = core.cfg.raced_cfg.attempt_timeout;
  let raced = race_for_quorum(
    core.cfg.raced_cfg,
    health_ref,
    core.now_ns(),
    &tally,
    |idx, stop| {
      let src = match family {
        IpFamily::V4 => core_snap.v4_source_li.borrow().get(idx).cloned(),
        IpFamily::V6 => core_snap.v6_source_li.borrow().get(idx).cloned(),
      };
      async move {
        let src = src?;
        if stop.is_aborted() {
          return None;
        }
        let sample = probe_stun_ephemeral(src.addr, attempt_dur).await.ok()?;
        let ok = match (family, sample.mapped.ip()) {
          (IpFamily::V4, IpAddr::V4(v4)) => is_public_ipv4(v4),
          (IpFamily::V6, IpAddr::V6(v6)) => is_public_ipv6(v6),
          _ => false,
        };
        if !ok {
          return None;
        }
        Some(ProbeVote {
          ip: sample.mapped.ip(),
          group_id: src.group_id,
          weight: 1,
        })
      }
    },
  )
  .await;

  if dht_enabled {
    let need_dht = tally.borrow().best().is_none_or(|(_, conf)| !conf);
    if need_dht && dht_vote_li.borrow().is_none() {
      let _ = timeout(
        core
          .cfg
          .raced_cfg
          .attempt_timeout
          .min(Duration::from_millis(700)),
        dht_done.notified(),
      )
      .await;
    }
    if let Some(li) = dht_vote_li.borrow_mut().take() {
      let mut t = tally.borrow_mut();
      for (idx, (ip, gid)) in li.into_iter().enumerate() {
        let _ = t.record(ip, gid.max(GROUP_DHT_BASE + (idx as u16)), 1);
      }
    }
  }

  let final_best = tally.borrow().best().or(raced);
  let (ip, confirmed) = match final_best {
    Some((addr, conf)) => (Some(addr), conf),
    None => (None, false),
  };
  let top_addr_li = match family {
    IpFamily::V4 => core
      .v4_source_li
      .borrow()
      .iter()
      .map(|s| s.addr)
      .take(4)
      .collect(),
    IpFamily::V6 => core
      .v6_source_li
      .borrow()
      .iter()
      .map(|s| s.addr)
      .take(4)
      .collect(),
  };
  (ip, confirmed, top_addr_li)
}

async fn probe_v4_lane(
  core: &Rc<ServiceCore>,
  local_public_v4: &[Ipv4Addr],
) -> (Option<Ipv4Addr>, bool, NatType, i16) {
  let local_li: Vec<IpAddr> = local_public_v4.iter().copied().map(IpAddr::V4).collect();
  let (best_ip, confirmed, top_addr_li) = race_family_quorum(core, IpFamily::V4, &local_li).await;
  let best_v4 = match best_ip {
    Some(IpAddr::V4(v4)) => Some(v4),
    _ => None,
  };
  let mut nat = if local_public_v4.iter().any(|&x| Some(x) == best_v4) {
    NatType::OpenInternet
  } else {
    NatType::Unknown
  };
  let mut stride = 0i16;
  if core.cfg.enable_nat_classify
    && best_v4.is_some()
    && let Ok(nat_res) = classify_nat(&top_addr_li, false, core.cfg.raced_cfg.attempt_timeout).await
  {
    nat = nat_res.nat;
    stride = nat_res.stride;
  }
  (best_v4, confirmed, nat, stride)
}

async fn probe_v6_lane(
  core: &Rc<ServiceCore>,
  local_public_v6: &[Ipv6Addr],
) -> (Option<Ipv6Addr>, bool, NatType) {
  let local_li: Vec<IpAddr> = local_public_v6.iter().copied().map(IpAddr::V6).collect();
  let (best_ip, confirmed, _) = race_family_quorum(core, IpFamily::V6, &local_li).await;
  let best_v6 = match best_ip {
    Some(IpAddr::V6(v6)) => Some(v6),
    _ => None,
  };
  let nat = match best_v6 {
    Some(v6) if local_public_v6.contains(&v6) => NatType::OpenInternet,
    Some(_) => NatType::PortRestricted,
    None => NatType::Unknown,
  };
  (best_v6, confirmed, nat)
}

async fn run_service_loop<M: NetChangeSource>(core: Rc<ServiceCore>, mut monitor: M) {
  let mut fail_shift = 0u32;

  loop {
    if core.stop.is_aborted() {
      break;
    }
    let snap = probe_once_core(&core).await;
    if !snap.online || snap.v4.is_some() || snap.v6.is_some() {
      fail_shift = 0;
    } else {
      fail_shift = (fail_shift + 1).min(5);
    }

    let base_wait = if !snap.online {
      core.cfg.refresh_interval
    } else if snap.v4.is_none() && snap.v6.is_none() {
      core
        .cfg
        .backoff_base
        .saturating_mul(1u32 << fail_shift)
        .min(core.cfg.backoff_cap)
    } else if snap.v4.is_none() || snap.v6.is_none() {
      core
        .cfg
        .missing_family_interval
        .min(core.cfg.refresh_interval)
    } else {
      core.cfg.refresh_interval
    };

    // Add +/- 10% jitter so fleets never synchronize probe bursts.
    let jitter_pct = fastrand::u64(90..=110);
    let wait_dur = (base_wait * u32::try_from(jitter_pct).unwrap_or(100)) / 100;

    enum WakeReason {
      TimerOrRefresh,
      NetChange,
      MonitorErr,
      Stop,
    }

    let reason = {
      let mut p_timer = pin!(sleep(wait_dur));
      let mut p_refresh = pin!(core.refresh_notify.notified());
      let mut p_net = pin!(monitor.next_change());
      let mut p_stop = pin!(core.stop.aborted());

      poll_fn(|cx| {
        if p_stop.as_mut().poll(cx).is_ready() {
          return Poll::Ready(WakeReason::Stop);
        }
        if p_refresh.as_mut().poll(cx).is_ready() || p_timer.as_mut().poll(cx).is_ready() {
          return Poll::Ready(WakeReason::TimerOrRefresh);
        }
        if let Poll::Ready(res) = p_net.as_mut().poll(cx) {
          return Poll::Ready(match res {
            Ok(ev) => {
              debug!("net change event: {ev:?}");
              WakeReason::NetChange
            }
            Err(err) => {
              warn!("net monitor error: {err}");
              WakeReason::MonitorErr
            }
          });
        }
        Poll::Pending
      })
      .await
    };

    match reason {
      WakeReason::Stop => break,
      WakeReason::MonitorErr => {
        if let Either::Left(()) = select(core.stop.aborted(), sleep(Duration::from_secs(5))).await {
          break;
        }
        continue;
      }
      WakeReason::TimerOrRefresh => {}
      WakeReason::NetChange => {
        fail_shift = 0;
        let info = scan_local_iface_li();
        if !info.has_non_loopback_up {
          let offline = PubIpSnapshot {
            online: false,
            ..core.snap.borrow().to_owned()
          };
          core.publish(offline);
        }
        // Debounce burst interface/DHCP/SLAAC changes into one probe round.
        let debounce_end = Instant::now() + core.cfg.debounce_window;
        loop {
          let rem = debounce_end.saturating_duration_since(Instant::now());
          if rem.is_zero() || core.stop.is_aborted() {
            break;
          }
          let mut p_sleep = pin!(sleep(rem));
          let mut p_net = pin!(monitor.next_change());
          let mut p_stop = pin!(core.stop.aborted());
          let got_more = poll_fn(|cx| {
            if p_stop.as_mut().poll(cx).is_ready() {
              return Poll::Ready(false);
            }
            if p_sleep.as_mut().poll(cx).is_ready() {
              return Poll::Ready(false);
            }
            if let Poll::Ready(Ok(ev)) = p_net.as_mut().poll(cx) {
              if ev.kind == NetChangeKind::LinkDown {
                debug!("debouncing link down event: {ev:?}");
              }
              return Poll::Ready(true);
            }
            Poll::Pending
          })
          .await;
          if !got_more {
            break;
          }
        }
        if core.stop.is_aborted() {
          break;
        }
      }
    }
  }
  warn!("pubip background loop stopped");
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
        group_id: GROUP_CUSTOM_BASE + (i as u16),
        prefer_cn: false,
      })
      .collect();
    let h_li = src_li
      .iter()
      .map(|s| SourceHealth::new(s.group_id, 1, s.prefer_cn))
      .collect();
    return (src_li, h_li);
  }

  let spec_li = if want_v6 {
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
