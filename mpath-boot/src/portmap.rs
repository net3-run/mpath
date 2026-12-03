//! Bounded PCP (RFC 6887) / NAT-PMP (RFC 6886) gateway lease management.
//!
//! A [`GatewayLease`] discovers nothing on the hot path: the caller passes the
//! gateway address, the task requests a mapping, renews it in the background,
//! and releases it on drop. Every request carries a short timeout, so a silent
//! gateway on CI can never stall bootstrap.

#[cfg(target_os = "macos")]
use std::ptr::null_mut;
use std::{
  cell::RefCell,
  net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
  rc::Rc,
  time::{Duration, Instant},
};

use hio::{
  Either,
  buf::{LocalBuf, LocalBufMut},
  net::try_current_net_core,
  select, spawn_local,
  sync::{AbortSource, Notify},
  time::{sleep, timeout},
  try_current_driver,
  udp::UdpSock,
};
use log::debug;
use mpath_nat::{
  MapLease, MapProtocol, MapRequest, PCP_LIFETIME_SEC, decode_natpmp_map, decode_pcp_map,
  renew_after_sec,
};

use crate::{deadline_after, pool::discover_local_ip};

/// Standard NAT-PMP / PCP gateway UDP port.
pub const GATEWAY_PORT: u16 = 5351;
/// Per-request response budget; a silent gateway falls back to PCP then backs off.
const REQUEST_TIMEOUT: Duration = Duration::from_millis(320);
/// Upper bound between failed mapping attempts.
const RETRY_CAP: Duration = Duration::from_secs(30);

/// Wire protocol used to talk to the gateway.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GatewayWire {
  NatPmp,
  Pcp,
}

/// Lease request for one or both transports of a boot pool.
#[derive(Clone, Debug)]
pub struct GatewayLeaseCfg {
  pub gateway: SocketAddr,
  pub wire: GatewayWire,
  pub udp_internal_port: u16,
  pub tcp_internal_port: u16,
  /// Test override; production derives the interval from the granted lifetime.
  pub renew_override: Option<Duration>,
}

/// Latest leases obtained from the gateway.
#[derive(Clone, Copy, Debug, Default)]
pub struct PortMapSnapshot {
  pub udp: Option<MapLease>,
  pub tcp: Option<MapLease>,
}

impl PortMapSnapshot {
  /// Public address of a granted UDP mapping (`None` until granted).
  #[must_use]
  pub fn udp_public_addr(&self, public_v4: Option<Ipv4Addr>) -> Option<SocketAddr> {
    let lease = self.udp?;
    let ip = if lease.external_ip.is_unspecified() {
      IpAddr::V4(public_v4?)
    } else if let Some(v4) = lease.external_ip.to_ipv4_mapped() {
      IpAddr::V4(v4)
    } else {
      IpAddr::V6(lease.external_ip)
    };
    Some(SocketAddr::new(ip, lease.external_port))
  }
}

/// Background gateway lease that renews automatically and releases on drop.
pub struct GatewayLease {
  stop: Rc<AbortSource>,
  snap: Rc<RefCell<PortMapSnapshot>>,
  notify: Rc<Notify>,
}

impl Drop for GatewayLease {
  fn drop(&mut self) {
    self.stop.abort();
  }
}

impl GatewayLease {
  /// Spawns lease tasks for the configured ports. Never blocks the caller.
  ///
  /// Returns `None` when called outside a `hio` runtime.
  #[must_use]
  pub fn spawn(cfg: GatewayLeaseCfg) -> Option<Self> {
    let _ = try_current_driver()?;
    let stop = Rc::new(AbortSource::new());
    let snap = Rc::new(RefCell::new(PortMapSnapshot::default()));
    let notify = Rc::new(Notify::new());
    if cfg.udp_internal_port != 0 {
      spawn_lease_task(
        cfg.clone(),
        MapProtocol::Udp,
        cfg.udp_internal_port,
        Rc::clone(&stop),
        Rc::clone(&snap),
        Rc::clone(&notify),
      );
    }
    if cfg.tcp_internal_port != 0 {
      let tcp_port = cfg.tcp_internal_port;
      spawn_lease_task(
        cfg,
        MapProtocol::Tcp,
        tcp_port,
        Rc::clone(&stop),
        Rc::clone(&snap),
        Rc::clone(&notify),
      );
    }
    Some(Self { stop, snap, notify })
  }

  /// Snapshot of the latest granted leases without blocking.
  #[must_use]
  pub fn snapshot(&self) -> PortMapSnapshot {
    *self.snap.borrow()
  }

  /// Waits up to `dur` for the first UDP lease, retrying nothing.
  pub async fn wait_ready(&self, dur: Duration) -> Option<PortMapSnapshot> {
    let deadline = deadline_after(dur);
    loop {
      let snap = self.snapshot();
      if snap.udp.is_some() || snap.tcp.is_some() {
        return Some(snap);
      }
      let rem = deadline.saturating_duration_since(Instant::now());
      if rem.is_zero() || timeout(rem, self.notify.notified()).await.is_err() {
        return None;
      }
    }
  }

  /// Stops renewal and releases the mapping on the next task poll.
  pub fn stop(&self) {
    self.stop.abort();
  }
}

fn spawn_lease_task(
  cfg: GatewayLeaseCfg,
  protocol: MapProtocol,
  internal_port: u16,
  stop: Rc<AbortSource>,
  snap: Rc<RefCell<PortMapSnapshot>>,
  notify: Rc<Notify>,
) {
  spawn_local(async move {
    let Some(core) = try_current_net_core() else {
      return;
    };
    let bind_ip = if cfg.gateway.is_ipv6() {
      IpAddr::V6(Ipv6Addr::UNSPECIFIED)
    } else {
      IpAddr::V4(Ipv4Addr::UNSPECIFIED)
    };
    let bind = SocketAddr::new(bind_ip, 0);
    let Ok(sock) = UdpSock::bind(core, bind) else {
      return;
    };
    let mut backoff = Duration::from_secs(1);
    loop {
      if stop.is_aborted() {
        return;
      }
      let req_res = match select(
        stop.aborted(),
        request_lease(&sock, &cfg, protocol, internal_port),
      )
      .await
      {
        Either::Left(()) => return,
        Either::Right(res) => res,
      };
      match req_res {
        Ok(active) => {
          publish(&snap, protocol, active.lease);
          notify.notify_waiter_li();
          backoff = Duration::from_secs(1);
          let renew = cfg.renew_override.unwrap_or_else(|| {
            Duration::from_secs(u64::from(renew_after_sec(active.lease.lifetime_sec)))
          });
          if let Either::Left(()) = select(stop.aborted(), sleep(renew)).await {
            release_lease(&sock, &cfg, protocol, internal_port, active).await;
            return;
          }
        }
        Err(err) => {
          clear(&snap, protocol);
          debug!("gateway {protocol:?} mapping failed ({err:?})");
          if let Either::Left(()) = select(stop.aborted(), sleep(backoff)).await {
            return;
          }
          backoff = (backoff * 2).min(RETRY_CAP);
        }
      }
    }
  })
  .detach();
}

fn clear(snap: &RefCell<PortMapSnapshot>, protocol: MapProtocol) {
  let mut cur = snap.borrow_mut();
  match protocol {
    MapProtocol::Udp => cur.udp = None,
    MapProtocol::Tcp => cur.tcp = None,
  }
}

fn publish(snap: &RefCell<PortMapSnapshot>, protocol: MapProtocol, lease: MapLease) {
  let mut cur = snap.borrow_mut();
  match protocol {
    MapProtocol::Udp => cur.udp = Some(lease),
    MapProtocol::Tcp => cur.tcp = Some(lease),
  }
}

#[derive(Clone, Copy, Debug)]
struct ActiveLease {
  lease: MapLease,
  wire: GatewayWire,
  nonce: [u8; 12],
}

async fn request_lease(
  sock: &UdpSock,
  cfg: &GatewayLeaseCfg,
  protocol: MapProtocol,
  internal_port: u16,
) -> Result<ActiveLease, ()> {
  match cfg.wire {
    GatewayWire::Pcp => request_pcp(sock, cfg.gateway, protocol, internal_port).await,
    GatewayWire::NatPmp => match request_natpmp(sock, cfg.gateway, protocol, internal_port).await {
      // RFC 6887 gateways may ignore legacy NAT-PMP: retry once with PCP.
      Ok(active) => Ok(active),
      Err(()) => request_pcp(sock, cfg.gateway, protocol, internal_port).await,
    },
  }
}

async fn request_natpmp(
  sock: &UdpSock,
  gateway: SocketAddr,
  protocol: MapProtocol,
  internal_port: u16,
) -> Result<ActiveLease, ()> {
  let req = MapRequest {
    protocol,
    internal_port,
    suggested_external_port: internal_port,
    lifetime_sec: 3600,
  };
  let mut raw = [0u8; 12];
  let len = req.encode_natpmp(&mut raw).map_err(|_| ())?;
  let pkt = raw.get(..len).ok_or(())?;
  send_raw(sock, gateway, pkt).await?;
  let (reply, reply_len) = recv_raw(sock, gateway).await?;
  let reply_slice = reply.as_slice().get(..reply_len).ok_or(())?;
  let lease = decode_natpmp_map(reply_slice).map_err(|_| ())?;
  if lease.internal_port != internal_port {
    return Err(());
  }
  Ok(ActiveLease {
    lease,
    wire: GatewayWire::NatPmp,
    nonce: [0u8; 12],
  })
}

async fn request_pcp(
  sock: &UdpSock,
  gateway: SocketAddr,
  protocol: MapProtocol,
  internal_port: u16,
) -> Result<ActiveLease, ()> {
  let mut nonce = [0u8; 12];
  fastrand::fill(&mut nonce);
  let client_ip = pcp_client_ip(sock, gateway);
  let req = MapRequest {
    protocol,
    internal_port,
    suggested_external_port: internal_port,
    lifetime_sec: PCP_LIFETIME_SEC,
  };
  let mut raw = [0u8; 60];
  let len = req
    .encode_pcp(&mut raw, client_ip, &nonce)
    .map_err(|_| ())?;
  let pkt = raw.get(..len).ok_or(())?;
  send_raw(sock, gateway, pkt).await?;
  let (reply, reply_len) = recv_raw(sock, gateway).await?;
  let reply_slice = reply.as_slice().get(..reply_len).ok_or(())?;
  let resp = decode_pcp_map(reply_slice).map_err(|_| ())?;
  match resp.lease {
    Some(lease) if resp.nonce == nonce && lease.internal_port == internal_port => Ok(ActiveLease {
      lease,
      wire: GatewayWire::Pcp,
      nonce,
    }),
    _ => Err(()),
  }
}

async fn release_lease(
  sock: &UdpSock,
  cfg: &GatewayLeaseCfg,
  protocol: MapProtocol,
  internal_port: u16,
  active: ActiveLease,
) {
  let req = MapRequest {
    protocol,
    internal_port,
    suggested_external_port: internal_port,
    lifetime_sec: 0,
  };
  let mut raw = [0u8; 60];
  let len = match active.wire {
    GatewayWire::NatPmp => req.encode_natpmp(&mut raw).unwrap_or(0),
    GatewayWire::Pcp => {
      // RFC 6887 requires the same client IP used to establish the mapping.
      let client_ip = pcp_client_ip(sock, cfg.gateway);
      req
        .encode_pcp(&mut raw, client_ip, &active.nonce)
        .unwrap_or(0)
    }
  };
  if len > 0
    && let Some(pkt) = raw.get(..len)
  {
    let _ = timeout(REQUEST_TIMEOUT, send_raw(sock, cfg.gateway, pkt)).await;
  }
}

async fn send_raw(sock: &UdpSock, dst: SocketAddr, raw: &[u8]) -> Result<(), ()> {
  let (res, _) = sock.send_to(LocalBuf::copy_from_slice(raw), dst).await;
  res.map(|_| ()).map_err(|_| ())
}

/// RFC 6887 requires the real client IPv6 source address in `MAP` requests.
fn pcp_client_ip(sock: &UdpSock, gateway: SocketAddr) -> Ipv6Addr {
  let ip = discover_local_ip(gateway.ip())
    .or_else(|| sock.local_addr().ok().map(|sa| sa.ip()))
    .unwrap_or(IpAddr::V6(Ipv6Addr::UNSPECIFIED));
  match ip {
    IpAddr::V6(v6) => v6,
    IpAddr::V4(v4) => v4.to_ipv6_mapped(),
  }
}

async fn recv_raw(sock: &UdpSock, expected: SocketAddr) -> Result<(LocalBufMut, usize), ()> {
  let recv = async {
    let mut buf = LocalBufMut::with_cap(128);
    loop {
      buf.clear();
      let (res, returned) = sock.recv_from(buf).await;
      buf = returned;
      let (n, src) = res.map_err(|_| ())?;
      if src == expected {
        return Ok((buf, n));
      }
    }
  };
  timeout(REQUEST_TIMEOUT, recv).await.map_err(|_| ())?
}

/// Discovers the IPv4 default gateway from the OS routing table.
#[must_use]
pub fn discover_default_gateway() -> Option<Ipv4Addr> {
  discover_default_gateway_impl()
}

#[cfg(target_os = "linux")]
fn discover_default_gateway_impl() -> Option<Ipv4Addr> {
  use std::fs;

  let table = fs::read_to_string("/proc/net/route").ok()?;
  for line in table.lines().skip(1) {
    let mut field = line.split_whitespace();
    let (Some(_iface), Some(dest), Some(gateway), Some(flag_hex)) =
      (field.next(), field.next(), field.next(), field.next())
    else {
      continue;
    };
    if dest != "00000000" {
      continue;
    }
    let Ok(flag) = u16::from_str_radix(flag_hex, 16) else {
      continue;
    };
    // RTF_GATEWAY: the entry points at a real next hop.
    if flag & 0x2 == 0 {
      continue;
    }
    let Ok(raw) = u32::from_str_radix(gateway, 16) else {
      continue;
    };
    return Some(Ipv4Addr::from(raw.to_ne_bytes()));
  }
  None
}

#[cfg(target_os = "macos")]
fn discover_default_gateway_impl() -> Option<Ipv4Addr> {
  use std::mem::size_of;

  let mut mib = [
    libc::CTL_NET,
    libc::PF_ROUTE,
    0,
    libc::AF_INET,
    libc::NET_RT_DUMP,
    0,
  ];
  let mut len = 0usize;
  // SAFETY: `mib` is a valid 6-element control array and a null buffer with
  // `len` asks the kernel for the required route-dump size.
  let rc = unsafe {
    libc::sysctl(
      mib.as_mut_ptr(),
      u32::try_from(mib.len()).unwrap_or(6),
      null_mut(),
      &raw mut len,
      null_mut(),
      0,
    )
  };
  if rc != 0 || len == 0 {
    return None;
  }
  let mut buf = vec![0u8; len];
  // SAFETY: `buf` has exactly `len` writable bytes and `len` is the value the
  // kernel reported for this MIB.
  let rc = unsafe {
    libc::sysctl(
      mib.as_mut_ptr(),
      u32::try_from(mib.len()).unwrap_or(6),
      buf.as_mut_ptr().cast(),
      &raw mut len,
      null_mut(),
      0,
    )
  };
  if rc != 0 {
    return None;
  }
  let used = buf.get(..len)?;
  parse_route_dump(used, size_of::<libc::rt_msghdr>())
}

#[cfg(target_os = "macos")]
fn parse_route_dump(raw: &[u8], hdr_len: usize) -> Option<Ipv4Addr> {
  let mut off = 0usize;
  while off + hdr_len <= raw.len() {
    // SAFETY: `off + hdr_len <= raw.len()` and `read_unaligned` accepts any alignment.
    let hdr = unsafe {
      raw
        .as_ptr()
        .add(off)
        .cast::<libc::rt_msghdr>()
        .read_unaligned()
    };
    let msg_len = hdr.rtm_msglen as usize;
    if msg_len < hdr_len || off + msg_len > raw.len() {
      break;
    }
    if i32::from(hdr.rtm_type) == libc::RTM_GET
      && hdr.rtm_flags & libc::RTF_GATEWAY != 0
      && let Some(gw) = parse_route_addr_li(raw, off + hdr_len, off + msg_len, hdr.rtm_addrs)
    {
      return Some(gw);
    }
    off += (msg_len + 3) & !3;
  }
  None
}

#[cfg(target_os = "macos")]
fn parse_route_addr_li(raw: &[u8], mut off: usize, end: usize, rtm_addrs: i32) -> Option<Ipv4Addr> {
  use std::mem::size_of;

  if rtm_addrs & (libc::RTA_DST | libc::RTA_GATEWAY) != (libc::RTA_DST | libc::RTA_GATEWAY) {
    return None;
  }
  let mut dst_default = false;
  let mut gateway = None;
  for idx in 0..libc::RTAX_MAX {
    if rtm_addrs & (1 << idx) == 0 {
      continue;
    }
    if off >= end || off + size_of::<libc::sockaddr>() > end {
      break;
    }
    // SAFETY: every routing address starts with a `sockaddr` inside `raw[off..end]`.
    let sa = unsafe {
      raw
        .as_ptr()
        .add(off)
        .cast::<libc::sockaddr>()
        .read_unaligned()
    };
    let sa_len = usize::from(sa.sa_len);
    if sa_len == 0 || off + sa_len > end {
      break;
    }
    if sa.sa_family as i32 == libc::AF_INET
      && sa_len >= size_of::<libc::sockaddr_in>()
      && off + size_of::<libc::sockaddr_in>() <= end
    {
      // SAFETY: `sa_family == AF_INET` and `sa_len >= size_of::<sockaddr_in>()` guarantee layout.
      let sin = unsafe {
        raw
          .as_ptr()
          .add(off)
          .cast::<libc::sockaddr_in>()
          .read_unaligned()
      };
      if idx == libc::RTAX_DST {
        dst_default = sin.sin_addr.s_addr == 0;
      } else if idx == libc::RTAX_GATEWAY {
        gateway = Some(Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr)));
      }
    }
    off += (sa_len + 3) & !3;
  }
  if dst_default { gateway } else { None }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn discover_default_gateway_impl() -> Option<Ipv4Addr> {
  None
}
