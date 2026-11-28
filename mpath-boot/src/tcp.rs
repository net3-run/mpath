use std::{
  cell::{Cell, RefCell},
  collections::VecDeque,
  hint::black_box,
  mem::take,
  net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
  rc::Rc,
  time::{Duration, Instant},
};

use fastrand::u64 as rand_u64;
use mpath_codec::{
  Decode, Encode, Reader, Result as CodecResult, Writer, decode_vec_bounded, encode_slice,
};
use mpath_ctl::{ControlChannel, ControlMsg};
use mpath_link::{AsyncLink, LinkAddr, LinkId, LinkKind};
use mpath_nat::NatType;
use mpath_obfs::{OBFS_HDR_LEN, ObfsKey, ObfsLink, ReplayWindow};
use mpath_pubip::{BUILTIN_STUN_V4_LI, BUILTIN_STUN_V6_LI, reflect_tcp_socket};
use mpath_punch::{
  CtlPunchSignal, PUNCH_PKT_LEN, PunchContext, PunchPacket, PunchProbeKind, PunchProfile,
  PunchStrategy, PunchedPath, TcpPuncher,
};
use mpath_qio::{LocalSlabPool, QioLink, SlabPage, TcpLink, dial_mux_tcp};
use qio::{
  Either,
  buf::{ReadRentExt, WriteRentExt},
  net::current_net_core,
  select, spawn_local,
  sync::{AbortSource, Notify},
  tcp::{TcpListener, TcpStream},
  time::{sleep, timeout},
};

use crate::{
  Error, Result,
  carrier::BootCarrier,
  pool::{discover_local_ip, push_cand},
  race::{CLIENT_GLARE_NONCE, SERVER_GLARE_NONCE},
};

/// Client asks the server to enter synchronized TCP simultaneous open.
pub const MSG_TCP_PUNCH_REQ: u16 = 0x8103;

const TCP_STUN_WAIT: Duration = Duration::from_millis(1200);
const TCP_PUNCH_TIMEOUT: Duration = Duration::from_secs(6);
const TCP_DIRECT_CONNECT_MAX: Duration = Duration::from_secs(3);
const MAX_TCP_ACCEPT_ATTEMPT_CNT: usize = 16;
const SIM_VERIFY_TIMEOUT: Duration = Duration::from_millis(800);
const SIM_RETRY_BACKOFF_MIN_MS: u64 = 10;
const SIM_RETRY_BACKOFF_MAX_MS: u64 = 100;
const OBFS_SIM_CTR_BASE: u64 = 1u64 << 60;

struct AbortOnDrop(Rc<AbortSource>);

impl Drop for AbortOnDrop {
  fn drop(&mut self) {
    self.0.abort();
  }
}

/// Wire-encoded candidate list produced by [`prepare_tcp_punch`] for RPC/SSH signaling.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TcpPunchCand {
  pub addr_li: Vec<LinkAddr>,
}

impl Encode for TcpPunchCand {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    encode_slice(w, &self.addr_li, 16)
  }
}

impl<'de> Decode<'de> for TcpPunchCand {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self {
      addr_li: decode_vec_bounded(r, 16)?,
    })
  }
}

/// Local reusable bind address plus external STUN-reflected candidates for TCP simultaneous open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreparedTcpPunch {
  pub local_bind: LinkAddr,
  pub cand: TcpPunchCand,
}

/// Probes TCP NAT reflection (`reflect_tcp_socket`) or falls back to a reused local bind.
pub async fn prepare_tcp_punch(peer_ip: IpAddr, _nonce: u64) -> PreparedTcpPunch {
  let unspec_ip = if peer_ip.is_ipv6() {
    IpAddr::V6(Ipv6Addr::UNSPECIFIED)
  } else {
    IpAddr::V4(Ipv4Addr::UNSPECIFIED)
  };
  let local_ip = if peer_ip.is_loopback() {
    peer_ip
  } else {
    discover_local_ip(peer_ip).unwrap_or(unspec_ip)
  };
  let bind_sa = SocketAddr::new(local_ip, 0);
  let stun_sa_li: Vec<SocketAddr> = if peer_ip.is_ipv6() {
    BUILTIN_STUN_V6_LI.iter().map(|spec| spec.addr).collect()
  } else {
    BUILTIN_STUN_V4_LI.iter().map(|spec| spec.addr).collect()
  };

  let mut cand_li = Vec::with_capacity(3);
  let mut actual_opt = None;
  match reflect_tcp_socket(bind_sa, &stun_sa_li, TCP_STUN_WAIT).await {
    Ok((actual, mapped)) if mapped == actual => {
      actual_opt = Some(LinkAddr::from_tcp_addr(actual));
      push_cand(&mut cand_li, LinkAddr::from_tcp_addr(actual), 120, false);
    }
    Ok((actual, mapped)) => {
      actual_opt = Some(LinkAddr::from_tcp_addr(actual));
      push_cand(&mut cand_li, LinkAddr::from_tcp_addr(mapped), 120, true);
      push_cand(&mut cand_li, LinkAddr::from_tcp_addr(actual), 100, false);
    }
    Err(_) => {
      if let Ok(listener) = TcpListener::bind_reused(current_net_core(), bind_sa)
        && let Ok(local) = listener.local_addr()
      {
        let la = LinkAddr::from_tcp_addr(local);
        actual_opt = Some(la);
        push_cand(&mut cand_li, la, 100, false);
      }
    }
  }
  let local_bind = actual_opt.unwrap_or_else(|| {
    let mut la = LinkAddr::unspec(if peer_ip.is_ipv6() {
      LinkKind::TcpV6
    } else {
      LinkKind::TcpV4
    });
    la.port_hint = 35_000;
    la
  });
  let addr_li: Vec<LinkAddr> = cand_li.into_iter().map(|c| c.addr).collect();
  PreparedTcpPunch {
    local_bind,
    cand: TcpPunchCand { addr_li },
  }
}

/// Builds the local punch profile.
///
/// The reflected (STUN-mapped) candidates must stay `reflexive` so
/// `TcpPuncher::pick_local_bind` never tries to bind a public NAT address; only
/// the real local endpoint is bindable.
fn to_punch_profile(cand_li: &[LinkAddr], local_bind: LinkAddr, nonce: u64) -> PunchProfile {
  let mut cands = Vec::with_capacity(cand_li.len());
  for &addr in cand_li {
    push_cand(&mut cands, addr, 100, addr != local_bind);
  }
  PunchProfile::new(NatType::FullCone, 0, nonce, cands)
}

/// Client-side synchronized TCP simultaneous open over [`ControlChannel`] (generic over `BootCarrier`).
pub async fn client_tcp_punch<Ctl: ControlChannel, C: BootCarrier>(
  ctl: &Ctl,
  carrier: C,
  peer_ip: IpAddr,
  peer_tcp_port: u16,
  session_token: u64,
  io_timeout: Duration,
) -> Result<Vec<PunchedPath<C::Link>>> {
  ctl
    .send(&ControlMsg::new(MSG_TCP_PUNCH_REQ, 1, Vec::new()))
    .await?;
  let prep = prepare_tcp_punch(peer_ip, CLIENT_GLARE_NONCE).await;
  let local_prof = to_punch_profile(&prep.cand.addr_li, prep.local_bind, CLIENT_GLARE_NONCE);
  let mut remote_cand = Vec::with_capacity(1);
  if peer_tcp_port != 0 {
    push_cand(
      &mut remote_cand,
      LinkAddr::from_tcp_addr(SocketAddr::new(peer_ip, peer_tcp_port)),
      100,
      true,
    );
  }
  let remote_prof = PunchProfile::new(NatType::FullCone, 0, SERVER_GLARE_NONCE, remote_cand);
  let host = carrier.make_host();
  let signal = CtlPunchSignal::new(ctl);
  let pctx = PunchContext::new(
    &host,
    &signal,
    session_token,
    &local_prof,
    &remote_prof,
    TCP_PUNCH_TIMEOUT.min(io_timeout),
  );
  Ok(TcpPuncher::default().initiate(&pctx).await?)
}

/// Server-side synchronized TCP simultaneous open answering `MSG_TCP_PUNCH_REQ`.
pub async fn server_tcp_punch<Ctl: ControlChannel, C: BootCarrier>(
  ctl: &Ctl,
  carrier: C,
  peer_ip: IpAddr,
  session_token: u64,
  io_timeout: Duration,
) -> Result<Vec<PunchedPath<C::Link>>> {
  let prep = prepare_tcp_punch(peer_ip, SERVER_GLARE_NONCE).await;
  let local_prof = to_punch_profile(&prep.cand.addr_li, prep.local_bind, SERVER_GLARE_NONCE);
  let remote_prof = PunchProfile::new(NatType::FullCone, 0, CLIENT_GLARE_NONCE, Vec::new());
  let host = carrier.make_host();
  let signal = CtlPunchSignal::new(ctl);
  let pctx = PunchContext::new(
    &host,
    &signal,
    session_token,
    &local_prof,
    &remote_prof,
    TCP_PUNCH_TIMEOUT.min(io_timeout),
  );
  Ok(TcpPuncher::default().respond(&pctx).await?)
}

type ObfsPunchedSlot = Rc<RefCell<Option<PunchedPath<ObfsLink<QioLink, SlabPage>>>>>;

/// Races direct `dial_mux_tcp` across all candidate server TCP addresses (public IPv4,
/// IPv6, overlay, LAN) and returns the first verified connection immediately.
pub async fn dial_mux_tcp_any(
  addr_li: &[SocketAddr],
  key: ObfsKey,
  dur: Duration,
) -> Result<PunchedPath<ObfsLink<QioLink, SlabPage>>> {
  if addr_li.is_empty() {
    return Err(Error::Timeout);
  }
  let stop = Rc::new(AbortSource::new());
  let _guard = AbortOnDrop(Rc::clone(&stop));
  let winner: ObfsPunchedSlot = Rc::new(RefCell::new(None));
  let pending = Rc::new(Cell::new(addr_li.len()));
  let notify = Rc::new(Notify::new());

  for &sa in addr_li {
    let stop_c = Rc::clone(&stop);
    let win_c = Rc::clone(&winner);
    let pend_c = Rc::clone(&pending);
    let wake_c = Rc::clone(&notify);
    spawn_local(async move {
      let started = Instant::now();
      let fut = dial_mux_tcp(sa, key, dur);
      if let Either::Right(Ok(obfs)) = select(stop_c.aborted(), fut).await {
        let mut w = win_c.borrow_mut();
        if w.is_none() {
          let wrapped = obfs.map_inner(QioLink::Tcp);
          *w = Some(PunchedPath {
            link: wrapped,
            remote: LinkAddr::from_tcp_addr(sa),
            rtt: started.elapsed(),
          });
          stop_c.abort();
        }
      }
      pend_c.set(pend_c.get().saturating_sub(1));
      wake_c.notify_one();
    })
    .detach();
  }

  let deadline = Instant::now() + dur;
  loop {
    if let Some(hit) = winner.borrow_mut().take() {
      return Ok(hit);
    }
    if pending.get() == 0 {
      return Err(Error::Timeout);
    }
    let rem = deadline.saturating_duration_since(Instant::now());
    if rem.is_zero() || timeout(rem, notify.notified()).await.is_err() {
      return Err(Error::Timeout);
    }
  }
}

async fn verify_obfs_tcp_sim_link(
  tcp: &TcpLink,
  remote: LinkAddr,
  key: ObfsKey,
  dir_client: bool,
  nonce: u64,
  ctr: &mut u64,
  deadline: Instant,
) -> bool {
  let pool = LocalSlabPool::new(2);
  let sid = key.session_id();
  let ping = PunchPacket::ping(sid, nonce, 1);
  let Some(mut tx_page) = pool.take_for(64) else {
    return false;
  };
  tx_page.prepare_len(OBFS_HDR_LEN + PUNCH_PKT_LEN);
  let n = match ping.encode_to(&mut tx_page.as_mut_slice()[OBFS_HDR_LEN..]) {
    Ok(l) => match key.seal_in_place(dir_client, *ctr, tx_page.as_mut_slice(), l) {
      Ok(total) => total,
      Err(_) => {
        pool.put(tx_page);
        return false;
      }
    },
    Err(_) => {
      pool.put(tx_page);
      return false;
    }
  };
  *ctr = ctr.wrapping_add(1);
  tx_page.truncate(n);
  let (res, returned) = tcp.send_to(&remote, tx_page).await;
  pool.put(returned);
  if res.is_err() {
    return false;
  }

  let Some(rx_page) = pool.take_for(128) else {
    return false;
  };
  let wait = SIM_VERIFY_TIMEOUT.min(deadline.saturating_duration_since(Instant::now()));
  let Ok((rx_res, mut rx_page)) = timeout(wait, tcp.recv_from(rx_page)).await else {
    return false;
  };
  let Ok((m, _)) = rx_res else {
    pool.put(rx_page);
    return false;
  };
  rx_page.truncate(m);
  let mut replay = ReplayWindow::new();
  let pkt_opt = key
    .open_in_place_checked(rx_page.as_mut_slice(), !dir_client, &mut replay)
    .ok()
    .and_then(|plain| PunchPacket::decode_verify(plain).ok())
    .filter(|pkt| pkt.session_token == sid && pkt.sender_nonce != nonce);
  pool.put(rx_page);

  let Some(pkt) = pkt_opt else {
    return false;
  };
  if pkt.kind == PunchProbeKind::Ping
    && let Some(mut pong_page) = pool.take_for(64)
  {
    let pong = pkt.pong(nonce);
    pong_page.prepare_len(OBFS_HDR_LEN + PUNCH_PKT_LEN);
    if let Ok(l) = pong.encode_to(&mut pong_page.as_mut_slice()[OBFS_HDR_LEN..])
      && let Ok(total) = key.seal_in_place(dir_client, *ctr, pong_page.as_mut_slice(), l)
    {
      *ctr = ctr.wrapping_add(1);
      pong_page.truncate(total);
      let (_, ret) = tcp.send_to(&remote, pong_page).await;
      pool.put(ret);
    } else {
      pool.put(pong_page);
    }
  }
  true
}

/// Performs obfuscated TCP simultaneous open (`TcpLink::sim_open_reuse` + `Ping`/`Pong` verify)
/// after pre-exchanged candidates, returning a raw ready [`TcpLink`] and observed RTT.
pub async fn obfs_tcp_sim_open(
  local_bind: LinkAddr,
  remote_li: &[LinkAddr],
  key: ObfsKey,
  dir_client: bool,
  dur: Duration,
) -> Result<(TcpLink, LinkAddr, Duration)> {
  if remote_li.is_empty() {
    return Err(Error::Timeout);
  }
  let local_sa = local_bind.to_socket_addr().map_err(|_| Error::Protocol)?;
  let started = Instant::now();
  let deadline = started + dur;
  let nonce = if dir_client {
    CLIENT_GLARE_NONCE
  } else {
    SERVER_GLARE_NONCE
  };
  let mut ctr = OBFS_SIM_CTR_BASE;

  for attempt in 0usize..4 {
    let now = Instant::now();
    if now >= deadline {
      break;
    }
    let target = remote_li[attempt % remote_li.len()];
    let Ok(target_sa) = target.to_socket_addr() else {
      continue;
    };
    let budget = TCP_DIRECT_CONNECT_MAX.min(deadline.saturating_duration_since(now));
    if let Ok(tcp) = TcpLink::sim_open_reuse(local_sa, target_sa, LinkId(0), budget).await
      && verify_obfs_tcp_sim_link(&tcp, target, key, dir_client, nonce, &mut ctr, deadline).await
    {
      return Ok((tcp, target, started.elapsed()));
    }
    let jitter = Duration::from_millis(
      SIM_RETRY_BACKOFF_MIN_MS + rand_u64(..=(SIM_RETRY_BACKOFF_MAX_MS - SIM_RETRY_BACKOFF_MIN_MS)),
    );
    let wait = jitter.min(deadline.saturating_duration_since(Instant::now()));
    if wait.is_zero() {
      break;
    }
    sleep(wait).await;
  }
  Err(Error::Timeout)
}

/// Dials the server's advertised TCP listener with an authenticated token (for 1-to-1 P2P servers).
pub async fn dial_server_tcp<C: BootCarrier>(
  carrier: &C,
  remote_sa: SocketAddr,
  tcp_cnt: usize,
  io_timeout: Duration,
  expected_tok: [u8; 32],
) -> Result<Vec<PunchedPath<C::Link>>> {
  let remote_addr = LinkAddr::from_tcp_addr(remote_sa);
  let connect_budget = io_timeout.min(TCP_DIRECT_CONNECT_MAX);
  struct TcpDialState<L: AsyncLink<SlabPage>> {
    done_cnt: usize,
    path_li: Vec<PunchedPath<L>>,
    err: Option<Error>,
  }

  let deadline = Instant::now() + io_timeout;
  let stop = Rc::new(AbortSource::new());
  let _stop_guard = AbortOnDrop(Rc::clone(&stop));
  let state = Rc::new(RefCell::new(TcpDialState {
    done_cnt: 0,
    path_li: Vec::with_capacity(tcp_cnt),
    err: None,
  }));
  let notify = Rc::new(Notify::new());
  for idx in 0..tcp_cnt {
    let id = LinkId(u32::try_from(idx + 1).unwrap_or(u32::MAX));
    let tok = expected_tok.to_vec();
    let carrier_c = carrier.clone();
    let task_stop = Rc::clone(&stop);
    let task_state = Rc::clone(&state);
    let task_notify = Rc::clone(&notify);
    spawn_local(async move {
      let outcome: Result<PunchedPath<C::Link>> = async {
        let rem = deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
          return Err(Error::Timeout);
        }
        let mut stream = match select(
          task_stop.aborted(),
          timeout(
            rem.min(connect_budget),
            TcpStream::connect(current_net_core(), remote_sa),
          ),
        )
        .await
        {
          Either::Left(()) => return Err(Error::ChannelClosed),
          Either::Right(res) => res.map_err(|_| Error::Timeout)??,
        };
        let rem = deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
          return Err(Error::Timeout);
        }
        let write_res = match select(task_stop.aborted(), timeout(rem, stream.write_all(tok))).await
        {
          Either::Left(()) => return Err(Error::ChannelClosed),
          Either::Right(res) => res.map_err(|_| Error::Timeout)?,
        };
        write_res.0?;
        let link = TcpLink::from_stream(stream, id)?;
        Ok(PunchedPath {
          link: carrier_c.wrap_tcp(link),
          remote: remote_addr,
          rtt: Duration::from_millis(1),
        })
      }
      .await;
      {
        let mut st = task_state.borrow_mut();
        st.done_cnt += 1;
        match outcome {
          Ok(path) => st.path_li.push(path),
          Err(err) if st.err.is_none() => {
            st.err = Some(err);
            task_stop.abort();
          }
          Err(_) => {}
        }
      }
      task_notify.notify_one();
    })
    .detach();
  }
  let mut out = Vec::with_capacity(tcp_cnt);
  loop {
    {
      let mut st = state.borrow_mut();
      if let Some(err) = st.err.take() {
        return Err(err);
      }
      if st.done_cnt >= tcp_cnt {
        out.append(&mut st.path_li);
        break;
      }
    }
    let wait = notify.notified();
    let rem = deadline.saturating_duration_since(Instant::now());
    if rem.is_zero() || timeout(rem, wait).await.is_err() {
      stop.abort();
      return Err(Error::Timeout);
    }
  }
  Ok(out)
}

/// Accepts and authenticates direct TCP connections on a 1-to-1 P2P server listener.
pub async fn accept_server_tcp<C: BootCarrier>(
  carrier: &C,
  tcp_listener: TcpListener,
  tcp_cnt: usize,
  io_timeout: Duration,
  expected_tok: [u8; 32],
) -> Result<Vec<PunchedPath<C::Link>>> {
  let deadline = Instant::now() + io_timeout;
  struct TcpAuthState {
    queue: VecDeque<Option<(TcpStream, SocketAddr)>>,
    in_flight: usize,
    listener_done: bool,
  }

  let stop = Rc::new(AbortSource::new());
  let _stop_guard = AbortOnDrop(Rc::clone(&stop));
  let state = Rc::new(RefCell::new(TcpAuthState {
    queue: VecDeque::with_capacity(MAX_TCP_ACCEPT_ATTEMPT_CNT),
    in_flight: 0,
    listener_done: false,
  }));
  let ready_notify = Rc::new(Notify::new());
  let accept_stop = Rc::clone(&stop);
  let accept_state = Rc::clone(&state);
  let accept_notify = Rc::clone(&ready_notify);
  let accept_handle = spawn_local(async move {
    let mut spawned = 0usize;
    while spawned < MAX_TCP_ACCEPT_ATTEMPT_CNT {
      let accepted = match select(accept_stop.aborted(), tcp_listener.accept()).await {
        Either::Left(()) | Either::Right(Err(_)) => break,
        Either::Right(Ok(pair)) => pair,
      };
      spawned += 1;
      accept_state.borrow_mut().in_flight += 1;
      let (mut stream, peer_sa) = accepted;
      let task_state = Rc::clone(&accept_state);
      let task_notify = Rc::clone(&accept_notify);
      let task_stop = Rc::clone(&accept_stop);
      spawn_local(async move {
        let rem = deadline.saturating_duration_since(Instant::now());
        let authed = if rem.is_zero() {
          None
        } else {
          match select(
            task_stop.aborted(),
            timeout(rem, stream.read_exact(Box::new([0u8; 32]))),
          )
          .await
          {
            Either::Right(Ok((Ok(()), got_tok))) if ct_eq_32(&got_tok, &expected_tok) => {
              Some((stream, peer_sa))
            }
            _ => None,
          }
        };
        {
          let mut st = task_state.borrow_mut();
          st.in_flight = st.in_flight.saturating_sub(1);
          st.queue.push_back(authed);
        }
        task_notify.notify_one();
      })
      .detach();
    }
    accept_state.borrow_mut().listener_done = true;
    accept_notify.notify_one();
  });

  let mut authed_li = Vec::with_capacity(tcp_cnt);
  while authed_li.len() < tcp_cnt {
    let item = loop {
      {
        let mut st = state.borrow_mut();
        if let Some(entry) = st.queue.pop_front() {
          break Some(entry);
        }
        if st.listener_done && st.in_flight == 0 {
          break None;
        }
      }
      let wait = ready_notify.notified();
      let rem = deadline.saturating_duration_since(Instant::now());
      if rem.is_zero() || timeout(rem, wait).await.is_err() {
        stop.abort();
        let _ = accept_handle.await;
        return Err(Error::Timeout);
      }
    };
    let Some(entry) = item else {
      break;
    };
    if let Some(pair) = entry {
      authed_li.push(pair);
    }
  }
  stop.abort();
  let _ = accept_handle.await;
  if authed_li.len() < tcp_cnt {
    return Err(Error::Auth);
  }
  let mut out = Vec::with_capacity(tcp_cnt);
  for (idx, (stream, peer_sa)) in take(&mut authed_li).into_iter().enumerate() {
    let id = LinkId(u32::try_from(idx + 1).unwrap_or(u32::MAX));
    let link = TcpLink::from_stream(stream, id)?;
    out.push(PunchedPath {
      link: carrier.wrap_tcp(link),
      remote: LinkAddr::from_tcp_addr(peer_sa),
      rtt: Duration::from_millis(1),
    });
  }
  Ok(out)
}

fn ct_eq_32(a: &[u8; 32], b: &[u8; 32]) -> bool {
  let diff = a
    .iter()
    .zip(b.iter())
    .fold(0u8, |acc, (&x, &y)| acc | (x ^ y));
  black_box(diff) == 0
}
