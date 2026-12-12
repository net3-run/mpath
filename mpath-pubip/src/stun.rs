use std::{
  cell::{Cell, RefCell},
  mem::take,
  net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
  rc::Rc,
  time::{Duration, Instant},
};

use hio::{
  buf::{IoBufMutExt, LocalBuf, LocalBufMut, ReadRentExt, WriteRentExt},
  net::{Domain, NetCore, SockCfg},
  spawn_local,
  sync::Notify,
  tcp::TcpSock,
  time::timeout,
  try_current_net_core,
  udp::UdpSock,
};
use log::debug;
use mpath_link::is_public_ip;
use mpath_nat::{Error as NatError, NatClassifier, NatProbeInput, NatType, StunReq, StunResp};

use crate::{
  AbortOnDrop, deadline_after,
  error::{Error, Result},
};

const STUN_MAX_PKT: usize = 512;
const STUN_HDR_LEN: usize = 20;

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

/// In-flight STUN probe: transaction id, server, send instant, and class bit.
type PendingProbe = ([u8; 12], SocketAddr, Instant, u8);

fn new_tx_id() -> [u8; 12] {
  let mut id = [0u8; 12];
  fastrand::fill(&mut id);
  id
}

fn encode_stun_req(change_ip: bool, change_port: bool) -> Result<([u8; 12], LocalBuf)> {
  let tx_id = new_tx_id();
  let req = StunReq {
    tx_id,
    change_ip,
    change_port,
    add_fingerprint: false,
  };
  let mut raw = [0u8; STUN_MAX_PKT];
  let len = req.encode_to(&mut raw)?;
  Ok((tx_id, LocalBuf::copy_from_slice(&raw[..len])))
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
  let (tx_id, pkt) = encode_stun_req(change_ip, change_port)?;

  let start = Instant::now();
  let (send_res, _) = sock.send_to(pkt, server).await;
  send_res?;

  let recv_fut = async {
    let mut buf = LocalBufMut::with_cap(STUN_MAX_PKT);
    loop {
      buf.clear();
      let (res, returned) = sock.recv_from(buf).await;
      buf = returned;
      let (n, from) = res?;
      let Some(pkt) = buf.as_slice().get(..n) else {
        continue;
      };
      let Ok(resp) = StunResp::decode_from(pkt) else {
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

/// Binds an ephemeral `hio` UDP socket matching `server`'s IP family and sends one STUN Binding Request.
pub async fn probe_stun_ephemeral(server: SocketAddr, wait_dur: Duration) -> Result<StunSample> {
  let core = try_current_net_core().ok_or(Error::NoRuntime)?;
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

  let mut tx_li: Vec<[u8; 12]> = Vec::with_capacity(filtered_li.len());
  for &srv in &filtered_li {
    let (tx_id, pkt) = encode_stun_req(false, false)?;
    if sock.send_to(pkt, srv).await.0.is_ok() {
      tx_li.push(tx_id);
    }
  }
  if tx_li.is_empty() {
    return Err(Error::NoPublicIp);
  }

  let recv_fut = async {
    let mut buf = LocalBufMut::with_cap(STUN_MAX_PKT);
    loop {
      buf.clear();
      let (res, returned) = sock.recv_from(buf).await;
      buf = returned;
      let (n, _) = res?;
      let Some(pkt) = buf.as_slice().get(..n) else {
        continue;
      };
      let Ok(resp) = StunResp::decode_from(pkt) else {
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

/// Probes the external TCP mapping of `local_bind` over RFC 5389 STUN/TCP.
///
/// Binds a reusable local socket and tries up to 3 same-family STUN servers,
/// returning `(actual_local, mapped)` for the first verified response.
pub async fn reflect_tcp_socket(
  local_bind: SocketAddr,
  server_li: &[SocketAddr],
  wait_dur: Duration,
) -> Result<(SocketAddr, SocketAddr)> {
  let want_v6 = local_bind.is_ipv6();
  let cand_li: Vec<SocketAddr> = server_li
    .iter()
    .copied()
    .filter(|sa| sa.is_ipv6() == want_v6)
    .take(3)
    .collect();
  if cand_li.is_empty() {
    return Err(Error::NoPublicIp);
  }

  let core = try_current_net_core().ok_or(Error::NoRuntime)?;
  let opt = SockCfg::new().with_reuse_addr_port().with_nodelay(true);
  let deadline = deadline_after(wait_dur);
  let cand_cnt = cand_li.len();
  let mut last_err = Error::NoPublicIp;
  for (idx, srv) in cand_li.into_iter().enumerate() {
    let rem = deadline.saturating_duration_since(Instant::now());
    if rem.is_zero() {
      break;
    }
    // Share the remaining budget across untried servers so one blackholed
    // endpoint cannot consume the whole window.
    let left = u32::try_from(cand_cnt - idx).unwrap_or(1);
    let budget = rem.checked_div(left).unwrap_or(rem);
    if budget.is_zero() {
      break;
    }
    match timeout(budget, probe_stun_tcp_once(&core, local_bind, srv, opt)).await {
      Ok(Ok(pair)) => return Ok(pair),
      Ok(Err(err)) => last_err = err,
      Err(_) => last_err = Error::Timeout,
    }
  }
  Err(last_err)
}

/// Sends one Binding Request over a fresh TCP connection bound to `local_bind`,
/// reads the exact 20-byte header plus declared body, and verifies the response.
async fn probe_stun_tcp_once(
  core: &NetCore,
  local_bind: SocketAddr,
  server: SocketAddr,
  opt: SockCfg,
) -> Result<(SocketAddr, SocketAddr)> {
  let mut stream = TcpSock::with_opt(core.clone(), Domain::from_addr(local_bind), opt)
    .bind(local_bind)?
    .connect(server)
    .await?;
  let actual_local = stream.local_addr()?;
  let (tx_id, req_pkt) = encode_stun_req(false, false)?;
  let (res, _) = stream.write_all(req_pkt).await;
  res?;

  let mut pkt = LocalBufMut::with_cap(STUN_MAX_PKT);
  let hdr_slice = pkt
    .try_slice_mut(0..STUN_HDR_LEN)
    .map_err(|_| Error::Nat(NatError::StunLen))?;
  let (res, hdr_slice) = stream.read_exact(hdr_slice).await;
  pkt = hdr_slice.into_inner();
  res?;
  let hdr = pkt.as_slice();
  if hdr.len() < STUN_HDR_LEN {
    return Err(Error::Nat(NatError::StunLen));
  }
  let body_len = usize::from(u16::from_be_bytes([hdr[2], hdr[3]]));
  if body_len > STUN_MAX_PKT - STUN_HDR_LEN || (body_len & 3) != 0 {
    return Err(Error::Nat(NatError::StunLen));
  }
  let body_slice = pkt
    .try_slice_mut(STUN_HDR_LEN..STUN_HDR_LEN + body_len)
    .map_err(|_| Error::Nat(NatError::StunLen))?;
  let (res, body_slice) = stream.read_exact(body_slice).await;
  pkt = body_slice.into_inner();
  res?;

  let raw_resp = pkt
    .as_slice()
    .get(..STUN_HDR_LEN + body_len)
    .ok_or(Error::Nat(NatError::StunLen))?;
  let resp = StunResp::decode_from(raw_resp)?;
  if resp.tx_id != tx_id {
    return Err(Error::NoPublicIp);
  }
  let mapped = resp.mapped.ok_or(Error::NoPublicIp)?;
  if !is_public_ip(mapped.ip()) {
    return Err(Error::NoPublicIp);
  }
  Ok((actual_local, mapped))
}

/// Runs concurrent multi-STUN NAT classification (EasyTier style, without hard-requiring `OTHER-ADDRESS`).
pub async fn classify_nat(
  server_li: &[SocketAddr],
  v6: bool,
  wait_dur: Duration,
) -> Result<NatProbeResult> {
  let core = try_current_net_core().ok_or(Error::NoRuntime)?;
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
  // One bit per probe class: plain, `change_port`, and `change_ip+port`.
  const DONE_MASK: u8 = 0b111;
  let mut pending_li: Vec<PendingProbe> = Vec::with_capacity(cand_li.len() * 3);
  for &srv in &cand_li {
    for (bit, cip, cport) in [
      (0b001, false, false),
      (0b010, false, true),
      (0b100, true, true),
    ] {
      if let Ok((tx_id, pkt)) = encode_stun_req(cip, cport)
        && sock.send_to(pkt, srv).await.0.is_ok()
      {
        pending_li.push((tx_id, srv, Instant::now(), bit));
      }
    }
  }

  let mut sample_li: Vec<StunSample> = Vec::new();
  // Per-server class bitmask so a fast plain reply cannot end collection before
  // the `change_port` / `change_ip` filtering replies arrive.
  let mut srv_mask_li = [0u8; 4];
  let collect_fut = async {
    let mut buf = LocalBufMut::with_cap(STUN_MAX_PKT);
    let deadline = deadline_after(wait_dur);
    while !pending_li.is_empty()
      && !srv_mask_li
        .iter()
        .take(cand_li.len())
        .all(|&mask| mask == DONE_MASK)
    {
      let rem = deadline.saturating_duration_since(Instant::now());
      if rem.is_zero() {
        break;
      }
      buf.clear();
      let Ok((res, returned)) = timeout(rem, sock.recv_from(buf)).await else {
        break;
      };
      buf = returned;
      let Ok((n, from)) = res else {
        break;
      };
      let Some(pkt) = buf.as_slice().get(..n) else {
        continue;
      };
      let Ok(resp) = StunResp::decode_from(pkt) else {
        continue;
      };
      let Some(pos) = pending_li.iter().position(|p| p.0 == resp.tx_id) else {
        continue;
      };
      let (_, srv, sent_at, class_bit) = pending_li.swap_remove(pos);
      let Some(mapped) = resp.mapped else {
        continue;
      };
      if is_public_ip(mapped.ip()) {
        if let Some(idx) = cand_li.iter().position(|cand| *cand == srv)
          && let Some(slot) = srv_mask_li.get_mut(idx)
        {
          *slot |= class_bit;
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

  let mut distinct_ip_li: Vec<IpAddr> = sample_li.iter().map(|s| s.mapped.ip()).collect();
  distinct_ip_li.sort_unstable();
  distinct_ip_li.dedup();
  let public_ip = distinct_ip_li.first().copied();

  let input = NatProbeInput {
    local_addr: (!local.ip().is_unspecified()).then_some(local),
    mapped_primary: Some(sample_li[0].mapped),
    mapped_other: None,
    mapped_stun_li: sample_li.iter().skip(1).map(|s| s.mapped).collect(),
    recv_change_ip_port: sample_li.iter().any(|s| s.from.ip() != s.server.ip()),
    recv_change_port: sample_li.iter().any(|s| s.from.port() != s.server.port()),
    port_sample_li: Vec::new(),
  };
  let mut report = NatClassifier::classify(&input);

  // If multi-STUN endpoints varied on a single public IP, issue one extra ephemeral bind probe
  // to confirm wrap-around stride (`SymmetricEasyInc` / `SymmetricEasyDec`) cleanly.
  if report.nat.is_symmetric()
    && distinct_ip_li.len() == 1
    && let Some(first_srv) = sample_li.first().map(|s| s.server)
    && let Ok(extra) = probe_stun_ephemeral(first_srv, wait_dur).await
  {
    let mut seq_input = input;
    seq_input.port_sample_li = vec![sample_li[0].mapped.port(), extra.mapped.port()];
    report = NatClassifier::classify(&seq_input);
    debug!(
      "extra symmetric STUN probe: base={} extra={} -> {:?} ({})",
      sample_li[0].mapped.port(),
      extra.mapped.port(),
      report.nat,
      report.stride
    );
  }

  Ok(NatProbeResult {
    nat: report.nat,
    public_ip,
    stride: report.stride,
    sample_li,
  })
}

/// Concurrently probes multiple STUN endpoints without blocking on slow/dead servers,
/// returning all valid samples obtained within `wait_dur`.
pub async fn probe_stun_batch(server_li: &[SocketAddr], wait_dur: Duration) -> Vec<StunSample> {
  let out = Rc::new(RefCell::new(Vec::with_capacity(server_li.len())));
  let done = Rc::new(Cell::new(0usize));
  let notify = Rc::new(Notify::new());
  let stop = AbortOnDrop::new();
  let total = server_li.len();

  for &srv in server_li {
    let out_c = Rc::clone(&out);
    let done_c = Rc::clone(&done);
    let wake = Rc::clone(&notify);
    let st = stop.token();
    spawn_local(async move {
      let res = crate::race_abort(&st, probe_stun_ephemeral(srv, wait_dur)).await;
      if let Some(Ok(sample)) = res {
        out_c.borrow_mut().push(sample);
      }
      done_c.set(done_c.get() + 1);
      wake.notify_waiter_li();
    })
    .detach();
  }

  let deadline = deadline_after(wait_dur);
  while done.get() < total {
    let rem = deadline.saturating_duration_since(Instant::now());
    if rem.is_zero() {
      stop.abort();
      break;
    }
    let _ = timeout(rem, notify.notified()).await;
  }

  take(&mut *out.borrow_mut())
}
