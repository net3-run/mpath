use std::{
  net::{IpAddr, SocketAddr, ToSocketAddrs},
  time::Duration,
};

use hio::{
  dns::{CONNECT_DELAY, race_connect},
  net::NetCore,
  spawn_blocking,
  tcp::{TcpStream, connect_host},
  time::timeout,
  try_current_net_core,
};

use crate::{Error, Result};

pub(super) async fn with_timeout<T>(
  dur: Duration,
  fut: impl Future<Output = Result<T>>,
) -> Result<T> {
  timeout(dur, fut).await.map_err(|_| Error::Timeout)?
}

/// Opens a TCP stream to `host:port`, resolving names through the hio DNS layer.
///
/// A literal IP dials directly. Otherwise `connect_host` uses the per-core
/// cached `hio` resolver and Happy Eyeballs; when that fails, the system
/// resolver runs on the blocking pool so `/etc/hosts` and platform name
/// resolution keep working.
pub(super) async fn connect_tcp(host: &str, port: u16) -> Result<TcpStream> {
  let core = try_current_net_core()
    .ok_or_else(|| Error::Protocol("SshClient::connect requires a hio Runtime".into()))?;
  if let Ok(ip) = host.parse::<IpAddr>() {
    return Ok(TcpStream::connect(core, SocketAddr::new(ip, port)).await?);
  }
  match connect_host(host, port).await {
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
