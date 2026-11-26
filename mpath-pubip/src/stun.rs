use std::{
  cell::RefCell,
  future::poll_fn,
  net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
  pin::pin,
  rc::Rc,
  task::Poll,
  time::{Duration, Instant},
};

use log::debug;
use mpath_nat::{NatType, StunReq, StunResp};
use qio::{
  buf::{LocalBuf, LocalBufMut},
  net::NetCore,
  spawn_local,
  sync::{AbortSource, Notify},
  time::timeout,
  try_current_driver,
  udp::UdpSock,
};

use crate::{
  addr::is_public_ip,
  error::{Error, Result},
};

const STUN_MAX_PKT: usize = 512;

/// Single STUN Binding response metadata and RTT.
#[derive(Clone, Copy, Debug)]
pub struct StunSample {
  pub server: SocketAddr,
  pub from: SocketAddr,
  pub mapped: SocketAddr,
  pub local: SocketAddr,
  pub rtt: Duration,
}

/// Summary of concurrent multi-STUN NAT classification for one address family.
#[derive(Clone, Debug)]
pub struct NatProbeResult {
  pub nat: NatType,
  pub public_ip: Option<IpAddr>,
  pub stride: i16,
  pub sample_li: Vec<StunSample>,
}

fn new_tx_id() -> [u8; 12] {
  let mut id = [0u8; 12];
  fastrand::fill(&mut id);
  id
}

/// Sends one RFC 5389/5780 STUN Binding Request over `sock` and awaits a verified response.
pub async fn probe_stun_once(
  sock: &UdpSock,
  server: SocketAddr,
  change_ip: bool,
  change_port: bool,
  wait_dur: Duration,
) -> Result<StunSample> {
  let local = sock.local_addr()?;
  let tx_id = new_tx_id();
  let req = StunReq {
    tx_id,
    change_ip,
    change_port,
    add_fingerprint: false,
  };
  let mut raw = [0u8; STUN_MAX_PKT];
  let len = req.encode_to(&mut raw)?;

  let start = Instant::now();
  let (send_res, _) = sock
    .send_to(LocalBuf::copy_from_slice(&raw[..len]), server)
    .await;
  send_res?;

  let recv_fut = async {
    loop {
      let buf = LocalBufMut::with_cap(STUN_MAX_PKT);
      let (res, buf) = sock.recv_from(buf).await;
      let (n, from) = res?;
      let Ok(resp) = StunResp::decode_from(&buf.as_slice()[..n]) else {
        continue;
      };
      if resp.tx_id != tx_id {
        continue;
      }
      let Some(mapped) = resp.mapped else {
        continue;
      };
      if !is_public_ip(mapped.ip()) {
        return Err(Error::NoPublicIp);
      }
      return Ok(StunSample {
        server,
        from,
        mapped,
        local,
        rtt: start.elapsed(),
      });
    }
  };

  match timeout(wait_dur, recv_fut).await {
    Ok(inner) => inner,
    Err(_) => Err(Error::Timeout),
  }
}

/// Binds an ephemeral `qio` UDP socket matching `server`'s IP family and sends one STUN Binding Request.
pub async fn probe_stun_ephemeral(server: SocketAddr, wait_dur: Duration) -> Result<StunSample> {
  let driver = try_current_driver().ok_or(Error::NoRuntime)?;
  let core = NetCore::new(driver);
  let bind_sa = match server {
    SocketAddr::V4(_) => SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0),
    SocketAddr::V6(_) => SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0),
  };
  let sock = UdpSock::bind(core, bind_sa)?;
  let res = probe_stun_once(&sock, server, false, false, wait_dur).await;
  let _ = sock.close().await;
  res
}

/// Probes external mapped address for an already-bound UDP socket by racing up to 3 STUN servers.
pub async fn reflect_udp_socket(
  sock: &UdpSock,
  server_li: &[SocketAddr],
  wait_dur: Duration,
) -> Result<SocketAddr> {
  if server_li.is_empty() {
    return Err(Error::NoPublicIp);
  }
  let local = sock.local_addr()?;
  let want_v6 = local.is_ipv6();
  let filtered_li: Vec<SocketAddr> = server_li
    .iter()
    .copied()
    .filter(|sa| sa.is_ipv6() == want_v6)
    .take(3)
    .collect();
  if filtered_li.is_empty() {
    return Err(Error::NoPublicIp);
  }

  let mut raw = [0u8; STUN_MAX_PKT];
  let mut tx_li: Vec<[u8; 12]> = Vec::with_capacity(filtered_li.len());
  for &srv in &filtered_li {
    let tx_id = new_tx_id();
    let req = StunReq {
      tx_id,
      change_ip: false,
      change_port: false,
      add_fingerprint: false,
    };
    let len = req.encode_to(&mut raw)?;
    let _ = sock
      .send_to(LocalBuf::copy_from_slice(&raw[..len]), srv)
      .await;
    tx_li.push(tx_id);
  }

  let recv_fut = async {
    loop {
      let buf = LocalBufMut::with_cap(STUN_MAX_PKT);
      let (res, buf) = sock.recv_from(buf).await;
      let (n, _) = res?;
      let Ok(resp) = StunResp::decode_from(&buf.as_slice()[..n]) else {
        continue;
      };
      if !tx_li.contains(&resp.tx_id) {
        continue;
      }
      if let Some(mapped) = resp.mapped
        && is_public_ip(mapped.ip())
      {
        return Ok(mapped);
      }
    }
  };

  match timeout(wait_dur, recv_fut).await {
    Ok(res) => res,
    Err(_) => Err(Error::Timeout),
  }
}

/// Runs concurrent multi-STUN NAT classification (EasyTier style, without hard-requiring `OTHER-ADDRESS`).
pub async fn classify_nat(
  server_li: &[SocketAddr],
  v6: bool,
  wait_dur: Duration,
) -> Result<NatProbeResult> {
  let driver = try_current_driver().ok_or(Error::NoRuntime)?;
  let core = NetCore::new(Rc::clone(&driver));
  let cand_li: Vec<SocketAddr> = server_li
    .iter()
    .copied()
    .filter(|sa| sa.is_ipv6() == v6)
    .take(4)
    .collect();
  if cand_li.len() < 2 {
    return Err(Error::NoPublicIp);
  }

  let bind_sa = if v6 {
    SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0)
  } else {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0)
  };
  let sock = UdpSock::bind(core, bind_sa)?;
  let local = sock.local_addr()?;

  // Send 3 probes per server (plain, change_port, change_ip+port) from ONE bound socket so
  // symmetric vs cone port allocation is observed cleanly on the same source port.
  let mut pending_li: Vec<([u8; 12], SocketAddr, Instant)> = Vec::new();
  let mut raw = [0u8; STUN_MAX_PKT];
  for &srv in &cand_li {
    for (cip, cport) in [(false, false), (false, true), (true, true)] {
      let tx_id = new_tx_id();
      let req = StunReq {
        tx_id,
        change_ip: cip,
        change_port: cport,
        add_fingerprint: false,
      };
      if let Ok(len) = req.encode_to(&mut raw) {
        let _ = sock
          .send_to(LocalBuf::copy_from_slice(&raw[..len]), srv)
          .await;
        pending_li.push((tx_id, srv, Instant::now()));
      }
    }
  }

  let mut sample_li: Vec<StunSample> = Vec::new();
  let mut seen_srv_li: Vec<SocketAddr> = Vec::with_capacity(cand_li.len());
  let collect_fut = async {
    let deadline = Instant::now() + wait_dur;
    while seen_srv_li.len() < cand_li.len() && !pending_li.is_empty() {
      let rem = deadline.saturating_duration_since(Instant::now());
      if rem.is_zero() {
        break;
      }
      let buf = LocalBufMut::with_cap(STUN_MAX_PKT);
      let Ok((res, buf)) = timeout(rem, sock.recv_from(buf)).await else {
        break;
      };
      let Ok((n, from)) = res else {
        break;
      };
      let Ok(resp) = StunResp::decode_from(&buf.as_slice()[..n]) else {
        continue;
      };
      let Some(pos) = pending_li.iter().position(|p| p.0 == resp.tx_id) else {
        continue;
      };
      let (_, srv, sent_at) = pending_li.swap_remove(pos);
      let Some(mapped) = resp.mapped else {
        continue;
      };
      if is_public_ip(mapped.ip()) {
        if !seen_srv_li.contains(&srv) {
          seen_srv_li.push(srv);
        }
        sample_li.push(StunSample {
          server: srv,
          from,
          mapped,
          local,
          rtt: sent_at.elapsed(),
        });
      }
    }
  };
  collect_fut.await;
  let _ = sock.close().await;

  if sample_li.len() < 2 {
    return Ok(NatProbeResult {
      nat: NatType::Unknown,
      public_ip: sample_li.first().map(|s| s.mapped.ip()),
      stride: 0,
      sample_li,
    });
  }

  let mut distinct_port_li: Vec<u16> = sample_li.iter().map(|s| s.mapped.port()).collect();
  distinct_port_li.sort_unstable();
  distinct_port_li.dedup();

  let mut distinct_ip_li: Vec<IpAddr> = sample_li.iter().map(|s| s.mapped.ip()).collect();
  distinct_ip_li.sort_unstable();
  distinct_ip_li.dedup();

  let ip_changed = sample_li.iter().any(|s| s.from.ip() != s.server.ip());
  let port_changed = sample_li.iter().any(|s| s.from.port() != s.server.port());
  let public_ip = distinct_ip_li.first().copied();

  if distinct_ip_li.len() == 1 && distinct_port_li.len() == 1 {
    let nat = if ip_changed {
      if sample_li.iter().any(|s| s.mapped.ip() == local.ip())
        && sample_li[0].mapped.port() == local.port()
      {
        NatType::OpenInternet
      } else if sample_li[0].mapped.port() == local.port() {
        NatType::NoPat
      } else {
        NatType::FullCone
      }
    } else if port_changed {
      NatType::Restricted
    } else {
      NatType::PortRestricted
    };
    return Ok(NatProbeResult {
      nat,
      public_ip,
      stride: 0,
      sample_li,
    });
  }

  // Mapped port varied across targets -> Symmetric NAT; perform 1 extra ephemeral bind test
  // on the same STUN server to classify EasyInc / EasyDec + stride (with 65535 wrap tolerance).
  let min_port = *distinct_port_li.first().unwrap_or(&0);
  let max_port = *distinct_port_li.last().unwrap_or(&u16::MAX);
  let mut nat = NatType::Symmetric;
  let mut stride = 0i16;
  if distinct_ip_li.len() == 1
    && max_port.saturating_sub(min_port) <= 32
    && let Some(first_srv) = sample_li.first().map(|s| s.server)
    && let Ok(extra) = probe_stun_ephemeral(first_srv, wait_dur).await
  {
    let ep = extra.mapped.port();
    let inc_diff = ep.wrapping_sub(max_port);
    let dec_diff = min_port.wrapping_sub(ep);
    if (1..100).contains(&inc_diff) {
      nat = NatType::SymmetricEasyInc;
      stride = i16::try_from(inc_diff).unwrap_or(1).max(1);
    } else if (1..100).contains(&dec_diff) {
      nat = NatType::SymmetricEasyDec;
      stride = -i16::try_from(dec_diff).unwrap_or(1).max(1);
    }
    debug!(
      "extra symmetric STUN probe: min={min_port} max={max_port} extra={ep} -> {nat:?} ({stride})"
    );
  }

  Ok(NatProbeResult {
    nat,
    public_ip,
    stride,
    sample_li,
  })
}

/// Concurrently probes multiple STUN endpoints without blocking on slow/dead servers,
/// returning all valid samples obtained within `wait_dur`.
pub async fn probe_stun_batch(server_li: &[SocketAddr], wait_dur: Duration) -> Vec<StunSample> {
  let out = Rc::new(RefCell::new(Vec::with_capacity(server_li.len())));
  let done = Rc::new(RefCell::new(0usize));
  let notify = Rc::new(Notify::new());
  let stop = Rc::new(AbortSource::new());
  let total = server_li.len();

  for &srv in server_li {
    let out_c = Rc::clone(&out);
    let done_c = Rc::clone(&done);
    let wake = Rc::clone(&notify);
    let st = Rc::clone(&stop);
    spawn_local(async move {
      let mut pfut = pin!(probe_stun_ephemeral(srv, wait_dur));
      let mut pstop = pin!(st.aborted());
      let res = poll_fn(|cx| {
        if pstop.as_mut().poll(cx).is_ready() {
          return Poll::Ready(Err(Error::Cancelled));
        }
        pfut.as_mut().poll(cx)
      })
      .await;
      if let Ok(sample) = res {
        out_c.borrow_mut().push(sample);
      }
      *done_c.borrow_mut() += 1;
      wake.notify_waiter_li();
    })
    .detach();
  }

  let deadline = Instant::now() + wait_dur;
  while *done.borrow() < total {
    let rem = deadline.saturating_duration_since(Instant::now());
    if rem.is_zero() {
      stop.abort();
      break;
    }
    let _ = timeout(rem, notify.notified()).await;
  }

  out.borrow_mut().drain(..).collect()
}
