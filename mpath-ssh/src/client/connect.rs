use std::{
  cell::RefCell,
  net::{IpAddr, SocketAddr, ToSocketAddrs},
  rc::Rc,
  time::{Duration, Instant},
};

use hio::{
  dns::{DEFAULT_CACHE_ENTRY, DnsCache, DnsCfg, Resolver, connect_happy_with},
  net::NetCore,
  spawn_blocking,
  tcp::TcpStream,
  time::timeout,
  try_current_net_core,
};
use hio_dns::{CONNECT_DELAY, load_system_cfg, race_connect};

use crate::{Error, Result};

const DNS_CFG_TTL: Duration = Duration::from_secs(30);

struct CachedDns {
  loaded_at: Instant,
  cfg: DnsCfg,
  cache: Rc<DnsCache>,
}

thread_local! {
  static DNS_STATE_CACHE: RefCell<Option<CachedDns>> = const { RefCell::new(None) };
}

async fn load_cached_dns(core: &NetCore) -> Result<Resolver> {
  let cached = DNS_STATE_CACHE.with(|cell| {
    let borrow = cell.borrow();
    borrow.as_ref().and_then(|c| {
      (c.loaded_at.elapsed() < DNS_CFG_TTL).then(|| (c.cfg.clone(), Rc::clone(&c.cache)))
    })
  });
  let (cfg, cache) = match cached {
    Some(pair) => pair,
    None => {
      let cfg = spawn_blocking(|| {
        let mut c = DnsCfg::new();
        load_system_cfg(&mut c);
        c
      })
      .await?;
      let cache = DNS_STATE_CACHE.with(|cell| {
        let mut slot = cell.borrow_mut();
        let cache = slot
          .as_ref()
          .map(|c| Rc::clone(&c.cache))
          .unwrap_or_else(|| DnsCache::new(DEFAULT_CACHE_ENTRY));
        *slot = Some(CachedDns {
          loaded_at: Instant::now(),
          cfg: cfg.clone(),
          cache: Rc::clone(&cache),
        });
        cache
      });
      (cfg, cache)
    }
  };
  Ok(Resolver::with_cache(core.clone(), cfg, cache))
}

pub(super) async fn with_timeout<T>(
  dur: Duration,
  fut: impl Future<Output = Result<T>>,
) -> Result<T> {
  timeout(dur, fut).await.map_err(|_| Error::Timeout)?
}

/// Opens a TCP stream to `host:port`, resolving names through the hio DNS layer.
///
/// A literal IP takes the direct path. A name is first resolved by the
/// thread-free happy-eyeballs resolver and raced across the returned addresses;
/// when that layer fails, the system resolver runs on the blocking pool so
/// `/etc/hosts` and platform name resolution keep working.
pub(super) async fn connect_tcp(host: &str, port: u16) -> Result<TcpStream> {
  let core = try_current_net_core()
    .ok_or_else(|| Error::Protocol("SshClient::connect requires a hio Runtime".into()))?;
  if let Ok(ip) = host.parse::<IpAddr>() {
    return Ok(TcpStream::connect(core, SocketAddr::new(ip, port)).await?);
  }
  match connect_resolved(&core, host, port).await {
    Ok(stream) => Ok(stream),
    Err(_) => connect_system(&core, host, port).await,
  }
}

/// Races TCP connections across `addr_li` with Happy Eyeballs stagger delay.
async fn race_connect_addr_li(
  core: &NetCore,
  host: &str,
  addr_li: Vec<SocketAddr>,
) -> Result<TcpStream> {
  if addr_li.is_empty() {
    return Err(Error::Config(format!(
      "ssh hostname '{host}' resolved to no address"
    )));
  }
  let dial_core = core.clone();
  race_connect(addr_li, CONNECT_DELAY, move |addr| {
    let core = dial_core.clone();
    async move { TcpStream::connect(core, addr).await }
  })
  .await
  .map_err(Error::from)
}

/// Resolves `host` with the cached hio resolver and races the interleaved addresses.
async fn connect_resolved(core: &NetCore, host: &str, port: u16) -> Result<TcpStream> {
  let resolver = load_cached_dns(core).await?;
  let dial_core = core.clone();
  let (stream, _) = connect_happy_with(&resolver, host, port, move |addr| {
    let core = dial_core.clone();
    async move { TcpStream::connect(core, addr).await }
  })
  .await?;
  Ok(stream)
}

/// Resolves `host` with the blocking system resolver and races each address.
async fn connect_system(core: &NetCore, host: &str, port: u16) -> Result<TcpStream> {
  let query_host = host.to_string();
  let addr_li = spawn_blocking(move || {
    (query_host.as_str(), port)
      .to_socket_addrs()
      .map(|it| it.collect::<Vec<_>>())
  })
  .await??;
  race_connect_addr_li(core, host, addr_li).await
}
