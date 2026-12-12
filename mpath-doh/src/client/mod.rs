use std::{cell::RefCell, net::IpAddr, num::NonZeroU8, rc::Rc, time::Duration};

use hio::{
  dns::{AddrList, DnsCache, DnsCfg, QueryKey, Resolver},
  join,
  req::{AlpnPolicy, Client},
  time::timeout,
  try_current_driver, try_current_net_core,
};
use hio_dns::{AddrQType, HostName};
use ihash::{HashMap, HashMapExt};

use crate::{
  bootstrap::{DEFAULT_PROVIDER_LI, DohProviderSpec, DohScheme},
  error::{DohError, Result},
  tls::install_webpki_root_li,
};

mod health;
mod race;

use health::ProviderHealth;

const NS_PER_SEC: u64 = 1_000_000_000;

/// Record type of one DoH query.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DohQType {
  A,
  Aaaa,
  Txt,
}

impl DohQType {
  /// Address record type, or `None` for the text type.
  #[inline]
  pub(super) const fn addr(self) -> Option<AddrQType> {
    match self {
      Self::A => Some(AddrQType::A),
      Self::Aaaa => Some(AddrQType::Aaaa),
      Self::Txt => None,
    }
  }
}

impl From<AddrQType> for DohQType {
  #[inline]
  fn from(qtype: AddrQType) -> Self {
    match qtype {
      AddrQType::A => Self::A,
      AddrQType::Aaaa => Self::Aaaa,
    }
  }
}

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

struct TxtCacheEntry {
  txt_li: Vec<String>,
  expire_ns: u64,
}

/// Decoded DoH wire payload (address list or TXT strings).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum DohAnswer {
  Addr(AddrList),
  Txt(Vec<String>),
}

/// Decoded DoH wire answer paired with its minimum record TTL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DohReply {
  pub(super) min_ttl: u32,
  pub(super) answer: DohAnswer,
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
  txt_cache: RefCell<HashMap<HostName, TxtCacheEntry>>,
  health_li: RefCell<Vec<ProviderHealth>>,
  client_li: RefCell<Vec<Option<Client>>>,
  url_li: Vec<String>,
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
        let norm = normalize_host(&p.sni);
        let host = if norm.contains(':') {
          format!("[{norm}]")
        } else {
          norm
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
    }
  }

  #[inline]
  fn now_ns(&self) -> u64 {
    self.addr_cache.now_ns()
  }

  fn get_client(&self, idx: usize) -> Result<Client> {
    let driver = try_current_driver().ok_or(DohError::NoRuntime)?;
    let mut client_li = self.client_li.borrow_mut();
    if let Some(Some(existing)) = client_li.get(idx)
      && Rc::ptr_eq(existing.driver(), &driver)
    {
      return Ok(existing.clone());
    }
    let spec = self.cfg.provider_li.get(idx).ok_or(DohError::AllFailed)?;
    let mut host_map: HashMap<String, Vec<IpAddr>> = HashMap::new();
    if !spec.ip_li.is_empty() {
      let norm = normalize_host(&spec.sni);
      if !norm.is_empty() {
        host_map.insert(norm, spec.ip_li.clone());
      }
    }
    // Clear fallback nameservers so single-family pinned providers never fall
    // through to `127.0.0.1:53` for the unpinned IP family.
    let dns_cfg = DnsCfg::new()
      .with_nameserver_li(Vec::new())
      .with_host_map(host_map)
      .with_timeout(self.cfg.attempt_timeout)
      .with_attempt_cnt(NonZeroU8::MIN);
    let net = try_current_net_core().ok_or(DohError::NoRuntime)?;
    let resolver = Resolver::new(net, dns_cfg);
    let mut builder = Client::builder(driver)
      .with_timeout(self.cfg.attempt_timeout)
      .with_max_redirect(0)
      .with_alpn(AlpnPolicy::Auto)
      .with_resolver(resolver);
    if spec.scheme == DohScheme::Https {
      builder = install_webpki_root_li(builder);
    }
    let client = builder.build()?;
    if let Some(slot) = client_li.get_mut(idx) {
      *slot = Some(client.clone());
    }
    Ok(client)
  }
}

fn normalize_host(raw: &str) -> String {
  let trimmed = raw.trim();
  let unbracketed = trimmed
    .strip_prefix('[')
    .and_then(|s| s.strip_suffix(']'))
    .unwrap_or(trimmed);
  unbracketed
    .strip_suffix('.')
    .unwrap_or(unbracketed)
    .to_ascii_lowercase()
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
    self.resolve_addr(host, AddrQType::A).await
  }

  /// Resolves `host` for IPv6 `AAAA` records.
  pub async fn resolve_aaaa(&self, host: &str) -> Result<AddrList> {
    self.resolve_addr(host, AddrQType::Aaaa).await
  }

  /// Concurrently resolves `AAAA` and `A` records over DoH, returning `(v6, v4)`
  /// without failing if only one address family succeeded.
  pub async fn resolve_dual(&self, host: &str) -> (AddrList, AddrList) {
    let mut v6 = AddrList::new();
    let mut v4 = AddrList::new();
    let _ = timeout(
      self.core.cfg.total_timeout,
      join(
        async {
          if let Ok(li) = self.resolve_addr(host, AddrQType::Aaaa).await {
            v6 = li;
          }
        },
        async {
          if let Ok(li) = self.resolve_addr(host, AddrQType::A).await {
            v4 = li;
          }
        },
      ),
    )
    .await;
    (v6, v4)
  }

  /// Resolves `TXT` records for `host` (used e.g. for `stun.easytier.cn`).
  pub async fn resolve_txt(&self, host: &str) -> Result<Vec<String>> {
    let host = HostName::new(host).ok_or(DohError::InvalidName)?;
    let now_ns = self.core.now_ns();
    if let Some(hit) = self.core.txt_cache.borrow().get(&host)
      && hit.expire_ns > now_ns
    {
      return Ok(hit.txt_li.clone());
    }
    let reply = self.query_raced(host.as_str(), DohQType::Txt).await?;
    let DohAnswer::Txt(txt_li) = reply.answer else {
      return Err(DohError::EmptyAnswer);
    };
    if txt_li.is_empty() {
      return Err(DohError::EmptyAnswer);
    }
    if reply.min_ttl > 0 {
      let now_ns = self.core.now_ns();
      let expire_ns = now_ns.saturating_add(u64::from(reply.min_ttl).saturating_mul(NS_PER_SEC));
      let cap = self.core.cfg.cache_cap.max(1);
      let mut cache = self.core.txt_cache.borrow_mut();
      if cache.len() >= cap && !cache.contains_key(&host) {
        cache.retain(|_, v| v.expire_ns > now_ns);
        if cache.len() >= cap
          && let Some(evict) = cache.keys().next().cloned()
        {
          cache.remove(&evict);
        }
      }
      cache.insert(
        host,
        TxtCacheEntry {
          txt_li: txt_li.clone(),
          expire_ns,
        },
      );
    }
    Ok(txt_li)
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
        ewma_rtt_us: h.rtt.ewma_rtt_us,
        fail_streak: h.rtt.fail_streak,
        ok_cnt: h.rtt.ok_cnt,
      })
      .collect()
  }

  async fn resolve_addr(&self, host: &str, qtype: AddrQType) -> Result<AddrList> {
    self.core.addr_cache.enable_reclaim();
    let key = QueryKey::new(host, qtype).map_err(DohError::from_dns)?;
    if let Some(hit) = self.core.addr_cache.get(&key) {
      return Ok((*hit).clone());
    }
    let reply = self.query_raced(key.host(), qtype.into()).await?;
    let DohAnswer::Addr(addr_li) = reply.answer else {
      return Err(DohError::EmptyAnswer);
    };
    if addr_li.is_empty() {
      return Err(DohError::EmptyAnswer);
    }
    if reply.min_ttl > 0 {
      self
        .core
        .addr_cache
        .insert(key, addr_li.clone(), reply.min_ttl);
    }
    Ok(addr_li)
  }
}

/// Convenience constructor using [`DohCfg::default`].
#[must_use]
pub fn default_resolver() -> DohResolver {
  DohResolver::new(DohCfg::default())
}
