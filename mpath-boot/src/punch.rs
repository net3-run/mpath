use std::{
  cell::RefCell,
  collections::VecDeque,
  mem,
  net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
  rc::Rc,
  time::{Duration, Instant},
};

use blake3::Hash as Blake3Hash;
use mpath_codec::{Decode, Encode, Reader, Result as CodecResult, Writer};
use mpath_ctl::{ControlChannel, ControlMsg, decode_payload, encode_payload_vec};
use mpath_link::{LinkAddr, LinkId};
use mpath_nat::NatType;
use mpath_pubip::{BUILTIN_STUN_V4_LI, BUILTIN_STUN_V6_LI, is_public_ip, reflect_tcp_socket};
use mpath_punch::{
  BOTH_EASY_SYM_SOCKET_CNT, CtlPunchSignal, DualStackProfile, Either, NoopSignal, PunchContext,
  PunchMethod, PunchProfile, PunchStrategy, PunchedPath, SPRAY_PORT_CNT, SYM_SOCKET_CNT,
  TcpPuncher, UdpProbeCfg, build_family_dst_li, exchange_dual_profile, probe_udp_links,
  select_punch_method, select2,
};
use mpath_qio::{QioLink, QioMpConn, QioMpPathAdder, QioPunchHost, QioUdpLink, TcpLink};
use qio::{
  buf::{ReadRentExt, WriteRentExt},
  net::current_net_core,
  spawn_local,
  sync::{AbortSource, Notify},
  tcp::{TcpListener, TcpStream},
  time::timeout,
};

use crate::{
  Error, Result,
  pool::{PreparedDualPunch, discover_local_ip, inject_hint_into_profile, push_cand},
};

/// Control message agreeing on UDP vs TCP multipath carrier after punch.
pub const MSG_CARRIER_READY: u16 = 0x8102;
/// Client asks the server to enter synchronized TCP simultaneous open.
pub const MSG_TCP_PUNCH_REQ: u16 = 0x8103;

pub const CLIENT_GLARE_NONCE: u64 = 2;
pub const SERVER_GLARE_NONCE: u64 = 1;

const DEFAULT_PUNCH_TIMEOUT: Duration = Duration::from_millis(2500);
const TCP_STUN_WAIT: Duration = Duration::from_millis(1200);
const TCP_PUNCH_TIMEOUT: Duration = Duration::from_secs(6);
const TCP_DIRECT_CONNECT_MAX: Duration = Duration::from_secs(3);
const MAX_TCP_ACCEPT_ATTEMPT_CNT: usize = 16;

struct AbortOnDrop(Rc<AbortSource>);

impl Drop for AbortOnDrop {
  fn drop(&mut self) {
    self.0.abort();
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CarrierReady {
  use_tcp: bool,
}

impl Encode for CarrierReady {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.bool(self.use_tcp)
  }
}

impl<'de> Decode<'de> for CarrierReady {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self { use_tcp: r.bool()? })
  }
}

struct DualPunchState {
  ready_li: Vec<PunchedPath<QioLink>>,
  pending_cnt: u8,
  adder: Option<QioMpPathAdder<QioLink>>,
}

/// Active multi-lane background punch race that continues upgrading live connections.
pub struct DualPunchRace {
  state: Rc<RefCell<DualPunchState>>,
  stop: Rc<AbortSource>,
}

impl Drop for DualPunchRace {
  fn drop(&mut self) {
    self.stop.abort();
  }
}

impl DualPunchRace {
  /// Attaches a live connection so slower lanes finishing later hot-add seamlessly.
  pub fn attach_conn(&self, conn: &QioMpConn<QioLink>) {
    let adder = conn.path_adder();
    let late = {
      let mut st = self.state.borrow_mut();
      st.adder = Some(adder);
      mem::take(&mut st.ready_li)
    };
    if !late.is_empty() {
      let _ = conn.add_punched_path_li(late);
    }
  }

  /// Stops all remaining punch lane tasks.
  pub fn abort(&self) {
    self.stop.abort();
  }
}

fn spawn_family_punch_lane(
  link_li: Vec<QioUdpLink>,
  local_prof: PunchProfile,
  remote_prof: PunchProfile,
  session_token: u64,
  state: Rc<RefCell<DualPunchState>>,
  notify: Rc<Notify>,
  stop: Rc<AbortSource>,
) {
  spawn_local(async move {
    let method = select_punch_method(local_prof.nat, remote_prof.nat);
    let spray_cnt = if method == PunchMethod::SymToCone {
      SPRAY_PORT_CNT
    } else {
      256
    };
    let (dst_li, ping_per_tick) = build_family_dst_li(&local_prof, &remote_prof, spray_cnt, 32);
    let local_sym = local_prof.nat.is_symmetric();
    let want_cnt = match method {
      PunchMethod::SymToCone if local_sym => SYM_SOCKET_CNT,
      PunchMethod::BothEasySym => BOTH_EASY_SYM_SOCKET_CNT,
      _ => link_li.len(),
    };
    let mut link_li = link_li;
    if link_li.len() < want_cnt {
      let is_v6 = local_prof
        .candidate_li
        .iter()
        .find_map(|c| c.addr.to_socket_addr().ok().map(|sa| sa.is_ipv6()))
        .or_else(|| {
          link_li
            .first()
            .and_then(|link| link.local().to_socket_addr().ok().map(|sa| sa.is_ipv6()))
        })
        .unwrap_or(false);
      let ip_unspec = if is_v6 {
        IpAddr::V6(Ipv6Addr::UNSPECIFIED)
      } else {
        IpAddr::V4(Ipv4Addr::UNSPECIFIED)
      };
      if let Ok(mut extra) =
        QioUdpLink::bind_pool(SocketAddr::new(ip_unspec, 0), want_cnt - link_li.len())
      {
        link_li.append(&mut extra);
      }
    }
    let target_cnt = if local_sym || method == PunchMethod::BothEasySym {
      1
    } else {
      link_li.len().clamp(1, 4)
    };
    if !dst_li.is_empty() && !link_li.is_empty() {
      let host = QioPunchHost::new();
      let signal = NoopSignal;
      let pctx = PunchContext::new(
        &host,
        &signal,
        session_token,
        &local_prof,
        &remote_prof,
        DEFAULT_PUNCH_TIMEOUT,
      );
      let mut qlink_li: Vec<QioLink> = link_li.into_iter().map(QioLink::Udp).collect();
      let cfg = UdpProbeCfg {
        target_cnt,
        burst_interval: Duration::from_millis(25),
        partial_grace: Duration::from_millis(150),
        ping_per_tick,
      };
      if let Either::Right(Ok(found)) = select2(
        stop.aborted(),
        probe_udp_links(&pctx, &mut qlink_li, &dst_li, cfg),
      )
      .await
      {
        let adder_opt = state.borrow().adder.clone();
        if let Some(adder) = adder_opt {
          let _ = adder.add_punched_path_li(found);
        } else if !stop.is_aborted() {
          state.borrow_mut().ready_li.extend(found);
        }
      }
    }
    {
      let mut st = state.borrow_mut();
      st.pending_cnt = st.pending_cnt.saturating_sub(1);
    }
    notify.notify_one();
  })
  .detach();
}

/// Races all active address families concurrently until the first lane punches cleanly.
pub async fn race_dual_stack_udp(
  prep: PreparedDualPunch,
  remote_prof: DualStackProfile,
  session_token: u64,
) -> (Option<Vec<PunchedPath<QioLink>>>, DualPunchRace) {
  let state = Rc::new(RefCell::new(DualPunchState {
    ready_li: Vec::new(),
    pending_cnt: 0,
    adder: None,
  }));
  let notify = Rc::new(Notify::new());
  let stop = Rc::new(AbortSource::new());

  let lane_li = [
    (prep.pub_v4_li, prep.local_prof.v4, remote_prof.v4),
    (prep.pub_v6_li, prep.local_prof.v6, remote_prof.v6),
    (
      prep.priv_v4_li,
      prep.local_prof.private_v4,
      remote_prof.private_v4,
    ),
    (
      prep.priv_v6_li,
      prep.local_prof.private_v6,
      remote_prof.private_v6,
    ),
  ];

  for (link_li, local_opt, remote_opt) in lane_li {
    if !link_li.is_empty()
      && let (Some(local_p), Some(remote_p)) = (local_opt, remote_opt)
      && !remote_p.candidate_li.is_empty()
    {
      state.borrow_mut().pending_cnt += 1;
      spawn_family_punch_lane(
        link_li,
        local_p,
        remote_p,
        session_token,
        Rc::clone(&state),
        Rc::clone(&notify),
        Rc::clone(&stop),
      );
    }
  }

  loop {
    {
      let st = state.borrow();
      if !st.ready_li.is_empty() || st.pending_cnt == 0 {
        break;
      }
    }
    notify.notified().await;
  }

  let initial = {
    let mut st = state.borrow_mut();
    if st.ready_li.is_empty() {
      None
    } else {
      Some(mem::take(&mut st.ready_li))
    }
  };
  (initial, DualPunchRace { state, stop })
}

/// Receives a bounded control-plane message matching `expected` kind.
pub async fn recv_ctl_kind<C: ControlChannel>(
  ctl: &C,
  expected: u16,
  io_timeout: Duration,
) -> Result<ControlMsg> {
  let msg = timeout(io_timeout, ctl.recv())
    .await
    .map_err(|_| Error::Timeout)??;
  if msg.kind != expected {
    return Err(Error::Protocol);
  }
  Ok(msg)
}

async fn exchange_carrier_ready<C: ControlChannel>(
  ctl: &C,
  local_use_tcp: bool,
  io_timeout: Duration,
) -> Result<bool> {
  let payload = encode_payload_vec(&CarrierReady {
    use_tcp: local_use_tcp,
  })?;
  ctl
    .send(&ControlMsg::new(MSG_CARRIER_READY, 1, payload))
    .await?;
  let peer = recv_ctl_kind(ctl, MSG_CARRIER_READY, io_timeout).await?;
  let peer_ready: CarrierReady = decode_payload(&peer.payload)?;
  Ok(local_use_tcp || peer_ready.use_tcp)
}

/// Exchanges dual-stack NAT profiles over `ctl`, injects SSH peer hints, and races 4-lane UDP punch.
pub async fn run_dual_udp_negotiation<C: ControlChannel>(
  ctl: &C,
  prep: PreparedDualPunch,
  client_hint: Option<(IpAddr, &[u16])>,
  session_token: u64,
  io_timeout: Duration,
) -> Result<(Option<Vec<PunchedPath<QioLink>>>, Option<DualPunchRace>)> {
  let signal = CtlPunchSignal::new(ctl);
  let mut remote_prof = timeout(
    io_timeout,
    exchange_dual_profile(&signal, &prep.local_prof, 1),
  )
  .await
  .map_err(|_| Error::Timeout)??;

  if let Some((rip, port_li)) = client_hint
    && (is_public_ip(rip) || rip.is_loopback())
  {
    match rip {
      IpAddr::V4(_) => inject_hint_into_profile(
        &mut remote_prof.v4,
        rip,
        port_li,
        SERVER_GLARE_NONCE,
        90,
        true,
      ),
      IpAddr::V6(_) => inject_hint_into_profile(
        &mut remote_prof.v6,
        rip,
        port_li,
        SERVER_GLARE_NONCE,
        90,
        true,
      ),
    }
  }

  let (found, race) = race_dual_stack_udp(prep, remote_prof, session_token).await;
  let use_tcp = exchange_carrier_ready(ctl, found.is_none(), io_timeout).await?;
  if !use_tcp && let Some(initial) = found {
    Ok((Some(initial), Some(race)))
  } else {
    race.abort();
    Ok((None, None))
  }
}

async fn build_tcp_punch_profile(peer_ip: IpAddr, nonce: u64) -> PunchProfile {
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

  let mut cand_li = Vec::with_capacity(2);
  match reflect_tcp_socket(bind_sa, &stun_sa_li, TCP_STUN_WAIT).await {
    Ok((actual, mapped)) if mapped == actual => {
      push_cand(&mut cand_li, LinkAddr::from_tcp_addr(actual), 120, false);
    }
    Ok((actual, mapped)) => {
      push_cand(&mut cand_li, LinkAddr::from_tcp_addr(mapped), 120, true);
      push_cand(&mut cand_li, LinkAddr::from_tcp_addr(actual), 100, false);
    }
    Err(_) => {
      if let Ok(listener) = TcpListener::bind_reused(current_net_core(), bind_sa)
        && let Ok(local) = listener.local_addr()
      {
        push_cand(&mut cand_li, LinkAddr::from_tcp_addr(local), 100, false);
      }
    }
  }
  PunchProfile::new(NatType::FullCone, 0, nonce, cand_li)
}

/// Client-side synchronized TCP simultaneous open after direct TCP failed.
pub async fn client_tcp_punch<C: ControlChannel>(
  ctl: &C,
  peer_ip: IpAddr,
  peer_tcp_port: u16,
  session_token: u64,
  io_timeout: Duration,
) -> Result<Vec<PunchedPath<QioLink>>> {
  ctl
    .send(&ControlMsg::new(MSG_TCP_PUNCH_REQ, 1, Vec::new()))
    .await?;
  let local_prof = build_tcp_punch_profile(peer_ip, CLIENT_GLARE_NONCE).await;
  let mut remote_cand = Vec::with_capacity(1);
  push_cand(
    &mut remote_cand,
    LinkAddr::from_tcp_addr(SocketAddr::new(peer_ip, peer_tcp_port)),
    100,
    true,
  );
  let remote_prof = PunchProfile::new(NatType::FullCone, 0, SERVER_GLARE_NONCE, remote_cand);
  let host = QioPunchHost::new();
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
pub async fn server_tcp_punch<C: ControlChannel>(
  ctl: &C,
  peer_ip: IpAddr,
  session_token: u64,
  io_timeout: Duration,
) -> Result<Vec<PunchedPath<QioLink>>> {
  let local_prof = build_tcp_punch_profile(peer_ip, SERVER_GLARE_NONCE).await;
  let remote_prof = PunchProfile::new(NatType::FullCone, 0, CLIENT_GLARE_NONCE, Vec::new());
  let host = QioPunchHost::new();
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

/// Dials the server's advertised TCP listener with an authenticated token.
pub async fn dial_server_tcp(
  remote_sa: SocketAddr,
  tcp_cnt: usize,
  io_timeout: Duration,
  expected_tok: [u8; 32],
) -> Result<Vec<PunchedPath<QioLink>>> {
  let remote_addr = LinkAddr::from_tcp_addr(remote_sa);
  let connect_budget = io_timeout.min(TCP_DIRECT_CONNECT_MAX);
  struct TcpDialState {
    done_cnt: usize,
    path_li: Vec<PunchedPath<QioLink>>,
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
    let task_stop = Rc::clone(&stop);
    let task_state = Rc::clone(&state);
    let task_notify = Rc::clone(&notify);
    spawn_local(async move {
      let outcome: Result<PunchedPath<QioLink>> = async {
        let rem = deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
          return Err(Error::Timeout);
        }
        let mut stream = match select2(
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
        let write_res =
          match select2(task_stop.aborted(), timeout(rem, stream.write_all(tok))).await {
            Either::Left(()) => return Err(Error::ChannelClosed),
            Either::Right(res) => res.map_err(|_| Error::Timeout)?,
          };
        write_res.0?;
        let link = TcpLink::from_stream(stream, id)?;
        Ok(PunchedPath {
          link: QioLink::Tcp(link),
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

/// Accepts and authenticates the client's direct TCP connections.
pub async fn accept_server_tcp(
  tcp_listener: TcpListener,
  tcp_cnt: usize,
  io_timeout: Duration,
  expected_tok: [u8; 32],
) -> Result<Vec<PunchedPath<QioLink>>> {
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
      let accepted = match select2(accept_stop.aborted(), tcp_listener.accept()).await {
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
          match select2(
            task_stop.aborted(),
            timeout(rem, stream.read_exact(Box::new([0u8; 32]))),
          )
          .await
          {
            Either::Right(Ok((Ok(()), got_tok)))
              if Blake3Hash::from(*got_tok) == Blake3Hash::from(expected_tok) =>
            {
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
  for (idx, (stream, peer_sa)) in authed_li.into_iter().enumerate() {
    let id = LinkId(u32::try_from(idx + 1).unwrap_or(u32::MAX));
    let link = TcpLink::from_stream(stream, id)?;
    out.push(PunchedPath {
      link: QioLink::Tcp(link),
      remote: LinkAddr::from_tcp_addr(peer_sa),
      rtt: Duration::from_millis(1),
    });
  }
  Ok(out)
}
