use std::{
  cell::{Cell, RefCell},
  cmp::Ordering,
  future::poll_fn,
  net::IpAddr,
  pin::pin,
  rc::Rc,
  task::Poll,
  time::{Duration, Instant},
};

use ihash::{HashMap, HashMapExt};
use log::debug;
use qio::{
  buf::LocalBuf,
  dns::{
    AddrList, DnsCache, DnsCfg, MAX_PKT_LEN, QType, QueryKey, Resolver, decode_reply,
    decode_txt_li, encode_query,
  },
  net::try_current_net_core,
  req::{AlpnPolicy, Client},
  spawn_local,
  sync::{AbortSource, Notify},
  time::timeout,
  try_current_driver,
};
use webpki_root_certs::TLS_SERVER_ROOT_CERTS;

use crate::{
  bootstrap::{DEFAULT_PROVIDER_LI, DohProviderSpec, DohScheme},
  error::{DohError, Result},
  filter::filter_addr_li,
};

const CONTENT_TYPE_DNS: &str = "application/dns-message";
const HEDGE_MIN_MS: u64 = 90;
const HEDGE_MAX_MS: u64 = 350;
const COOLDOWN_BASE_NS: u64 = 2_000_000_000;
const COOLDOWN_MAX_NS: u64 = 60_000_000_000;
const NS_PER_SEC: u64 = 1_000_000_000;
const INIT_EWMA_RTT_US_CN: u32 = 80_000;
const INIT_EWMA_RTT_US_GLOBAL: u32 = 120_000;

/// Runtime configuration of one DoH upstream provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DohProvider {
  pub label: String,
  pub scheme: DohScheme,
  pub sni: String,
  pub path: String,
  pub port: u16,
  pub ip_li: Vec<IpAddr>,
  pub is_cn: bool,
  pub group_id: u16,
}

impl From<&DohProviderSpec> for DohProvider {
  fn from(spec: &DohProviderSpec) -> Self {
    Self {
      label: spec.label.to_owned(),
      scheme: spec.scheme,
      sni: spec.sni.to_owned(),
      path: spec.path.to_owned(),
      port: spec.port,
      ip_li: spec.ip_li.to_vec(),
      is_cn: spec.is_cn,
      group_id: spec.group_id,
    }
  }
}

/// Configuration for the multi-source raced DoH resolver.
#[derive(Clone, Debug)]
pub struct DohCfg {
  pub provider_li: Vec<DohProvider>,
  pub prefer_cn: bool,
  pub wave_size: usize,
  pub hedge_delay: Duration,
  pub attempt_timeout: Duration,
  pub total_timeout: Duration,
  pub cache_cap: usize,
}

impl Default for DohCfg {
  fn default() -> Self {
    Self {
      provider_li: DEFAULT_PROVIDER_LI.iter().map(DohProvider::from).collect(),
      prefer_cn: true,
      wave_size: 2,
      hedge_delay: Duration::from_millis(140),
      attempt_timeout: Duration::from_millis(1500),
      total_timeout: Duration::from_millis(3000),
      cache_cap: 256,
    }
  }
}

#[derive(Clone, Copy, Debug)]
struct ProviderHealth {
  ewma_rtt_us: u32,
  fail_streak: u8,
  cooldown_until_ns: u64,
  ok_cnt: u32,
}

impl ProviderHealth {
  const fn new(is_cn: bool) -> Self {
    Self {
      ewma_rtt_us: if is_cn {
        INIT_EWMA_RTT_US_CN
      } else {
        INIT_EWMA_RTT_US_GLOBAL
      },
      fail_streak: 0,
      cooldown_until_ns: 0,
      ok_cnt: 0,
    }
  }

  fn record_ok(&mut self, rtt_us: u32) {
    let clamped = rtt_us.clamp(1_000, 5_000_000);
    if self.ok_cnt == 0 {
      self.ewma_rtt_us = clamped;
    } else {
      // EWMA with alpha = 1/4 for rapid adaptation without oscillation.
      self.ewma_rtt_us = ((u64::from(self.ewma_rtt_us) * 3 + u64::from(clamped)) / 4) as u32;
    }
    self.fail_streak = 0;
    self.cooldown_until_ns = 0;
    self.ok_cnt = self.ok_cnt.saturating_add(1);
  }

  fn record_fail(&mut self, now_ns: u64) {
    self.fail_streak = self.fail_streak.saturating_add(1).min(8);
    let shift = u32::from(self.fail_streak.saturating_sub(1).min(5));
    let cool = (COOLDOWN_BASE_NS << shift).min(COOLDOWN_MAX_NS);
    self.cooldown_until_ns = now_ns.saturating_add(cool);
  }

  fn score(&self, prefer_cn: bool, is_cn: bool) -> u64 {
    let penalty = 1u64 + u64::from(self.fail_streak);
    let cn_bonus = if prefer_cn && is_cn { 0u64 } else { 15_000u64 };
    u64::from(self.ewma_rtt_us) * penalty + cn_bonus
  }
}

struct TxtCacheEntry {
  txt_li: Vec<String>,
  expire_ns: u64,
}

/// Decoded DoH wire answer (shared representation for `A`, `AAAA`, and `TXT`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DohReply {
  pub min_ttl: u32,
  pub addr_li: AddrList,
  pub txt_li: Vec<String>,
}

/// Snapshot summary of one DoH provider's adaptive latency state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderStat {
  pub label: String,
  pub ewma_rtt_us: u32,
  pub fail_streak: u8,
  pub ok_cnt: u32,
}

struct DohCore {
  cfg: DohCfg,
  addr_cache: Rc<DnsCache>,
  txt_cache: RefCell<HashMap<String, TxtCacheEntry>>,
  health_li: RefCell<Vec<ProviderHealth>>,
  client_li: RefCell<Vec<Option<Client>>>,
  url_li: Vec<String>,
  epoch: Instant,
}

impl DohCore {
  fn new(cfg: DohCfg) -> Self {
    let cnt = cfg.provider_li.len();
    let health_li = cfg
      .provider_li
      .iter()
      .map(|p| ProviderHealth::new(p.is_cn))
      .collect();
    let url_li = cfg
      .provider_li
      .iter()
      .map(|p| {
        let host = if p.sni.contains(':') && !p.sni.starts_with('[') {
          format!("[{}]", p.sni)
        } else {
          p.sni.clone()
        };
        let path = if p.path.starts_with('/') {
          p.path.as_str()
        } else {
          "/dns-query"
        };
        if p.port == default_port(p.scheme) {
          format!("{}://{host}{path}", p.scheme.as_str())
        } else {
          format!("{}://{host}:{}{path}", p.scheme.as_str(), p.port)
        }
      })
      .collect();
    let client_li = vec![None; cnt];
    Self {
      addr_cache: DnsCache::new(cfg.cache_cap.max(16)),
      txt_cache: RefCell::new(HashMap::new()),
      health_li: RefCell::new(health_li),
      client_li: RefCell::new(client_li),
      url_li,
      cfg,
      epoch: Instant::now(),
    }
  }

  #[inline]
  fn now_ns(&self) -> u64 {
    self.epoch.elapsed().as_nanos() as u64
  }

  fn get_client(&self, idx: usize) -> Result<Client> {
    let driver = try_current_driver().ok_or(DohError::NoRuntime)?;
    let mut client_li = self.client_li.borrow_mut();
    if let Some(Some(existing)) = client_li.get(idx)
      && Rc::ptr_eq(existing.driver(), &driver)
    {
      return Ok(existing.clone());
    }
    let spec = &self.cfg.provider_li[idx];
    let mut host_map: HashMap<String, Vec<IpAddr>> = HashMap::new();
    if !spec.ip_li.is_empty() {
      host_map.insert(spec.sni.to_ascii_lowercase(), spec.ip_li.clone());
    }
    let dns_cfg = DnsCfg::new()
      .with_host_map(host_map)
      .with_timeout(self.cfg.attempt_timeout)
      .with_attempt_cnt(1);
    let net = try_current_net_core().ok_or(DohError::NoRuntime)?;
    let resolver = Resolver::new(net, dns_cfg);
    let mut builder = Client::builder(driver)
      .with_timeout(self.cfg.attempt_timeout)
      .with_max_redirect(0)
      .with_alpn(AlpnPolicy::Auto)
      .with_resolver(resolver);
    if spec.scheme == DohScheme::Https {
      for cert in TLS_SERVER_ROOT_CERTS {
        builder = builder.with_root_cert(cert.as_ref().to_vec());
      }
    }
    let client = builder.build()?;
    client_li[idx] = Some(client.clone());
    Ok(client)
  }

  fn rank_provider_li(&self, now_ns: u64) -> Vec<usize> {
    let health_li = self.health_li.borrow();
    let prefer_cn = self.cfg.prefer_cn;
    let mut ready_li: Vec<usize> = (0..health_li.len())
      .filter(|&i| {
        !self.cfg.provider_li[i].ip_li.is_empty() && health_li[i].cooldown_until_ns <= now_ns
      })
      .collect();
    let mut cooled_li: Vec<usize> = (0..health_li.len())
      .filter(|&i| {
        !self.cfg.provider_li[i].ip_li.is_empty() && health_li[i].cooldown_until_ns > now_ns
      })
      .collect();

    let cmp_score = |&a: &usize, &b: &usize| -> Ordering {
      let sa = health_li[a].score(prefer_cn, self.cfg.provider_li[a].is_cn);
      let sb = health_li[b].score(prefer_cn, self.cfg.provider_li[b].is_cn);
      sa.cmp(&sb)
    };
    ready_li.sort_by(cmp_score);
    cooled_li.sort_by(cmp_score);

    // Ensure wave 0 keeps provider diversity across distinct groups & regions so one
    // broken ISP path cannot stall every slot of the first wave.
    if ready_li.len() >= 2 {
      let first_cn = self.cfg.provider_li[ready_li[0]].is_cn;
      let first_grp = self.cfg.provider_li[ready_li[0]].group_id;
      if let Some(pos) = ready_li.iter().skip(1).position(|&i| {
        let p = &self.cfg.provider_li[i];
        p.is_cn != first_cn || p.group_id != first_grp
      }) {
        let idx = pos + 1;
        if idx > 1 {
          ready_li.swap(1, idx);
        }
      }
    }

    ready_li.extend(cooled_li);
    ready_li
  }

  fn adaptive_hedge_delay(&self) -> Duration {
    let mut rtt_li: Vec<u32> = self
      .health_li
      .borrow()
      .iter()
      .filter(|h| h.ok_cnt > 0)
      .map(|h| h.ewma_rtt_us)
      .collect();
    if rtt_li.is_empty() {
      return self.cfg.hedge_delay;
    }
    rtt_li.sort_unstable();
    let p75_idx = (rtt_li.len() * 3 / 4).min(rtt_li.len() - 1);
    let ms = ((u64::from(rtt_li[p75_idx]) * 3 / 2) / 1000).clamp(HEDGE_MIN_MS, HEDGE_MAX_MS);
    Duration::from_millis(ms)
  }
}

const fn default_port(scheme: DohScheme) -> u16 {
  match scheme {
    DohScheme::Https => 443,
    DohScheme::Http => 80,
  }
}

/// Thread-local multi-source RFC 8484 DoH resolver with bootstrap IP pinning,
/// latency-ranked hedged racing, poison filtering, and TTL caching.
#[derive(Clone)]
pub struct DohResolver {
  core: Rc<DohCore>,
}

impl DohResolver {
  #[must_use]
  pub fn new(cfg: DohCfg) -> Self {
    Self {
      core: Rc::new(DohCore::new(cfg)),
    }
  }

  /// Resolves `host` for IPv4 `A` records.
  pub async fn resolve_a(&self, host: &str) -> Result<AddrList> {
    self.resolve_addr(host, QType::A).await
  }

  /// Resolves `host` for IPv6 `AAAA` records.
  pub async fn resolve_aaaa(&self, host: &str) -> Result<AddrList> {
    self.resolve_addr(host, QType::Aaaa).await
  }

  /// Concurrently resolves `AAAA` and `A` records over DoH, returning `(v6, v4)`
  /// without failing if only one address family succeeded.
  pub async fn resolve_dual(&self, host: &str) -> (AddrList, AddrList) {
    let v6_res: Rc<RefCell<Option<AddrList>>> = Rc::new(RefCell::new(None));
    let v4_res: Rc<RefCell<Option<AddrList>>> = Rc::new(RefCell::new(None));
    let done_cnt = Rc::new(Cell::new(0u8));
    let notify = Rc::new(Notify::new());

    for (slot, qtype) in [
      (Rc::clone(&v6_res), QType::Aaaa),
      (Rc::clone(&v4_res), QType::A),
    ] {
      let core = Rc::clone(&self.core);
      let name = host.to_owned();
      let done = Rc::clone(&done_cnt);
      let wake = Rc::clone(&notify);
      spawn_local(async move {
        let me = Self { core };
        if let Ok(li) = me.resolve_addr(&name, qtype).await {
          *slot.borrow_mut() = Some(li);
        }
        done.set(done.get() + 1);
        wake.notify_waiter_li();
      })
      .detach();
    }

    let wait_all = async {
      while done_cnt.get() < 2 {
        notify.notified().await;
      }
    };
    let _ = timeout(self.core.cfg.total_timeout, wait_all).await;

    let v6 = v6_res.borrow_mut().take().unwrap_or_default();
    let v4 = v4_res.borrow_mut().take().unwrap_or_default();
    (v6, v4)
  }

  /// Resolves `TXT` records for `host` (used e.g. for `stun.easytier.cn`).
  pub async fn resolve_txt(&self, host: &str) -> Result<Vec<String>> {
    let key = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if key.is_empty() {
      return Err(DohError::InvalidName);
    }
    let now_ns = self.core.now_ns();
    if let Some(hit) = self.core.txt_cache.borrow().get(&key)
      && hit.expire_ns > now_ns
    {
      return Ok(hit.txt_li.clone());
    }
    let reply = self.query_raced(&key, QType::Txt).await?;
    if reply.txt_li.is_empty() {
      return Err(DohError::EmptyAnswer);
    }
    if reply.min_ttl > 0 {
      let expire_ns = now_ns.saturating_add(u64::from(reply.min_ttl).saturating_mul(NS_PER_SEC));
      self.core.txt_cache.borrow_mut().insert(
        key,
        TxtCacheEntry {
          txt_li: reply.txt_li.clone(),
          expire_ns,
        },
      );
    }
    Ok(reply.txt_li)
  }

  /// Returns current adaptive health statistics for all configured providers.
  #[must_use]
  pub fn stat_li(&self) -> Vec<ProviderStat> {
    let health_li = self.core.health_li.borrow();
    self
      .core
      .cfg
      .provider_li
      .iter()
      .zip(health_li.iter())
      .map(|(spec, h)| ProviderStat {
        label: spec.label.clone(),
        ewma_rtt_us: h.ewma_rtt_us,
        fail_streak: h.fail_streak,
        ok_cnt: h.ok_cnt,
      })
      .collect()
  }

  async fn resolve_addr(&self, host: &str, qtype: QType) -> Result<AddrList> {
    let key = QueryKey::new(host, qtype)?;
    if let Some(hit) = self.core.addr_cache.get(&key) {
      return Ok(hit);
    }
    let reply = self.query_raced(key.host(), qtype).await?;
    if reply.addr_li.is_empty() {
      return Err(DohError::EmptyAnswer);
    }
    if reply.min_ttl > 0 {
      self
        .core
        .addr_cache
        .insert(key, reply.addr_li.clone(), reply.min_ttl);
    }
    Ok(reply.addr_li)
  }

  async fn query_raced(&self, host: &str, qtype: QType) -> Result<DohReply> {
    let mut pkt_buf = [0u8; MAX_PKT_LEN];
    // RFC 8484 Section 4.1 mandates DNS header ID 0 for HTTP/cache friendliness.
    let pkt_len = encode_query(&mut pkt_buf, 0, host, qtype).map_err(DohError::from_dns)?;
    let pkt_bytes: Rc<[u8]> = Rc::from(&pkt_buf[..pkt_len]);
    let host_rc: Rc<str> = Rc::from(host);

    let now_ns = self.core.now_ns();
    let order_li = self.core.rank_provider_li(now_ns);
    if order_li.is_empty() {
      return Err(DohError::AllFailed);
    }

    let wave_size = self.core.cfg.wave_size.max(1);
    let hedge_delay = self.core.adaptive_hedge_delay();
    let deadline = Instant::now() + self.core.cfg.total_timeout;

    struct RaceState {
      winner: Option<DohReply>,
      in_flight: usize,
      last_err: Option<DohError>,
    }

    let state = Rc::new(RefCell::new(RaceState {
      winner: None,
      in_flight: 0,
      last_err: None,
    }));
    let notify = Rc::new(Notify::new());
    let stop = Rc::new(AbortSource::new());
    let mut cursor = 0usize;

    loop {
      // Launch next wave up to `wave_size`.
      let wave_end = (cursor + wave_size).min(order_li.len());
      for &prov_idx in &order_li[cursor..wave_end] {
        let client = match self.core.get_client(prov_idx) {
          Ok(c) => c,
          Err(err) => {
            state.borrow_mut().last_err = Some(err);
            continue;
          }
        };
        let url = self.core.url_li[prov_idx].clone();
        let label = self.core.cfg.provider_li[prov_idx].label.clone();
        let host_c = Rc::clone(&host_rc);
        let payload = Rc::clone(&pkt_bytes);
        let core = Rc::clone(&self.core);
        let st = Rc::clone(&state);
        let wake = Rc::clone(&notify);
        let task_stop = Rc::clone(&stop);

        state.borrow_mut().in_flight += 1;
        spawn_local(async move {
          let t0 = Instant::now();
          let res = run_single_doh(&client, &url, &host_c, qtype, &payload, &task_stop).await;
          let rtt_us = (t0.elapsed().as_micros() as u32).max(1);
          let cur_ns = core.now_ns();
          let mut st_mut = st.borrow_mut();
          st_mut.in_flight = st_mut.in_flight.saturating_sub(1);
          match res {
            Ok(reply) => {
              core.health_li.borrow_mut()[prov_idx].record_ok(rtt_us);
              if st_mut.winner.is_none() {
                debug!("doh {label} resolved {host_c} in {}ms", rtt_us / 1000);
                st_mut.winner = Some(reply);
                task_stop.abort();
              }
            }
            Err(err) => {
              if !task_stop.is_aborted() {
                core.health_li.borrow_mut()[prov_idx].record_fail(cur_ns);
                debug!("doh {label} failed for {host_c}: {err}");
              }
              if !matches!(st_mut.last_err, Some(DohError::NxDomain)) {
                st_mut.last_err = Some(err);
              }
            }
          }
          wake.notify_waiter_li();
        })
        .detach();
      }
      cursor = wave_end;

      // Wait until either a winner arrives, this wave's hedge timer fires, or everything finishes.
      let mut hedge_deadline = Instant::now() + hedge_delay;
      loop {
        let (done, in_flight) = {
          let st = state.borrow();
          if let Some(winner) = st.winner.clone() {
            return Ok(winner);
          }
          (cursor >= order_li.len() && st.in_flight == 0, st.in_flight)
        };
        if done {
          stop.abort();
          return Err(
            state
              .borrow_mut()
              .last_err
              .take()
              .unwrap_or(DohError::AllFailed),
          );
        }
        let now = Instant::now();
        if now >= deadline {
          stop.abort();
          return Err(DohError::Timeout);
        }
        let next_tick = if cursor < order_li.len() {
          deadline.min(hedge_deadline)
        } else {
          deadline
        };
        if now >= next_tick && cursor < order_li.len() {
          break;
        }
        let step_dur = next_tick.saturating_duration_since(now);
        let notified = notify.notified();
        let _ = timeout(step_dur, notified).await;
        if cursor < order_li.len() && in_flight == 0 {
          // Current wave already failed fast; launch next wave immediately without waiting full hedge.
          hedge_deadline = Instant::now();
          break;
        }
      }
    }
  }
}

async fn run_single_doh(
  client: &Client,
  url: &str,
  host: &str,
  qtype: QType,
  wire_req: &[u8],
  stop: &AbortSource,
) -> Result<DohReply> {
  if stop.is_aborted() {
    return Err(DohError::Timeout);
  }
  let fut = async {
    let resp = client
      .post(url)
      .header("content-type", CONTENT_TYPE_DNS)
      .header("accept", CONTENT_TYPE_DNS)
      .body_local(LocalBuf::copy_from_slice(wire_req))
      .send()
      .await?;
    let status = resp.status().as_u16();
    if status != 200 {
      return Err(DohError::HttpStatus(status));
    }
    let body = resp.into_buf().await?;
    let mut reply = if qtype == QType::Txt {
      let txt = decode_txt_li(body.as_slice(), 0).map_err(DohError::from_dns)?;
      DohReply {
        min_ttl: txt.min_ttl,
        addr_li: AddrList::new(),
        txt_li: txt.txt_li,
      }
    } else {
      let dns = decode_reply(body.as_slice(), 0, qtype).map_err(DohError::from_dns)?;
      DohReply {
        min_ttl: dns.min_ttl,
        addr_li: dns.addr_li,
        txt_li: Vec::new(),
      }
    };
    if matches!(qtype, QType::A | QType::Aaaa) {
      let had_any = !reply.addr_li.is_empty();
      reply.addr_li = filter_addr_li(host, reply.addr_li);
      if reply.addr_li.is_empty() {
        return Err(if had_any {
          DohError::PoisonedAnswer
        } else {
          DohError::EmptyAnswer
        });
      }
    } else if reply.txt_li.is_empty() {
      return Err(DohError::EmptyAnswer);
    }
    Ok(reply)
  };

  let mut pinned_fut = pin!(fut);
  let mut stop_fut = pin!(stop.aborted());
  poll_fn(|cx| {
    if stop_fut.as_mut().poll(cx).is_ready() {
      return Poll::Ready(Err(DohError::Timeout));
    }
    pinned_fut.as_mut().poll(cx)
  })
  .await
}

/// Convenience constructor using [`DohCfg::default`].
#[must_use]
pub fn default_resolver() -> DohResolver {
  DohResolver::new(DohCfg::default())
}
