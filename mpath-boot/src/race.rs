use std::{
  cell::RefCell,
  mem::take,
  net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
  pin::pin,
  rc::Rc,
  time::Duration,
};

use hio::{
  Either, select, spawn_local,
  sync::{AbortSource, Notify},
  time::timeout,
};
use mpath_codec::{Decode, Encode, Reader, Result as CodecResult, Writer};
use mpath_ctl::{ControlChannel, ControlMsg, decode_payload, encode_payload_vec};
use mpath_hio::{HioLink, HioMpConn, HioMpPathAdder, HioUdpLink, SlabPage};
use mpath_link::{AsyncLink, LinkAddr, is_public_ip};
use mpath_nat::NatType;
use mpath_obfs::{ObfsKey, ObfsLink};
use mpath_punch::{
  BOTH_EASY_SYM_SOCKET_CNT, CtlPunchSignal, DualStackProfile, NoopSignal, PunchContext,
  PunchMethod, PunchProfile, PunchedPath, SPRAY_PORT_CNT, SYM_SOCKET_CNT, UdpProbeCfg,
  build_family_dst_li, exchange_dual_profile, probe_udp_link_li, select_punch_method,
};

use crate::{
  Error, Result,
  carrier::{BootCarrier, ObfsCarrier},
  pool::{PreparedDualPunch, inject_hint_into_profile, profile_slot_mut},
};

/// Control message agreeing on UDP vs TCP multipath carrier after punch.
pub const MSG_CARRIER_READY: u16 = 0x8102;
pub const CLIENT_GLARE_NONCE: u64 = 2;
pub const SERVER_GLARE_NONCE: u64 = 1;

const BURST_INTERVAL: Duration = Duration::from_millis(25);
const PARTIAL_GRACE: Duration = Duration::from_millis(150);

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

struct DualPunchState<L: AsyncLink<SlabPage>> {
  ready_li: Vec<PunchedPath<L>>,
  pending_cnt: u8,
  adder: Option<HioMpPathAdder<L>>,
}

/// Active 4-lane background punch race that continues upgrading live connections
/// across slower address families (`v4` / `v6` / private / overlay) seamlessly.
pub struct DualPunchRace<L: AsyncLink<SlabPage>> {
  state: Rc<RefCell<DualPunchState<L>>>,
  stop: Rc<AbortSource>,
}

/// Initial punched paths, the background hot-upgrade race, and the peer's dual-stack profile.
pub type DualUdpOutcome<L> = (
  Option<Vec<PunchedPath<L>>>,
  Option<DualPunchRace<L>>,
  DualStackProfile,
);

impl<L: AsyncLink<SlabPage>> Drop for DualPunchRace<L> {
  fn drop(&mut self) {
    self.stop.abort();
  }
}

impl<L: AsyncLink<SlabPage> + 'static> DualPunchRace<L> {
  /// Attaches a live connection so slower lanes finishing later hot-add seamlessly.
  pub fn attach_conn(&self, conn: &HioMpConn<L>) {
    let adder = conn.path_adder();
    let late = {
      let mut st = self.state.borrow_mut();
      st.adder = Some(adder);
      take(&mut st.ready_li)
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

/// Aborts the remaining punch lanes when UDP negotiation is abandoned before a
/// [`DualPunchRace`] is returned (Happy Eyeballs cancels the losing future).
struct StopGuard {
  stop: Rc<AbortSource>,
  armed: bool,
}

impl Drop for StopGuard {
  fn drop(&mut self) {
    if self.armed {
      self.stop.abort();
    }
  }
}

struct RaceCoord<L: AsyncLink<SlabPage>> {
  state: Rc<RefCell<DualPunchState<L>>>,
  notify: Rc<Notify>,
  stop: Rc<AbortSource>,
}

impl<L: AsyncLink<SlabPage>> Clone for RaceCoord<L> {
  fn clone(&self) -> Self {
    Self {
      state: Rc::clone(&self.state),
      notify: Rc::clone(&self.notify),
      stop: Rc::clone(&self.stop),
    }
  }
}

#[expect(
  clippy::too_many_arguments,
  reason = "one lane needs carrier, sockets, both profiles, token, timeout, and shared coord"
)]
fn spawn_family_punch_lane<C: BootCarrier>(
  carrier: C,
  link_li: Vec<HioUdpLink>,
  local_prof: PunchProfile,
  remote_prof: PunchProfile,
  session_token: u64,
  udp_timeout: Duration,
  coord: RaceCoord<C::Link>,
) {
  spawn_local(async move {
    let RaceCoord {
      state,
      notify,
      stop,
    } = coord;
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
      let mtu_hint = link_li.first().map_or(0, |l| l.meta().mtu);
      if let Ok(extra) =
        HioUdpLink::bind_pool(SocketAddr::new(ip_unspec, 0), want_cnt - link_li.len())
      {
        link_li.extend(extra.into_iter().map(|l| l.with_mtu(mtu_hint)));
      }
    }
    let target_cnt = if local_sym || method == PunchMethod::BothEasySym {
      1
    } else {
      link_li.len().clamp(1, 4)
    };
    if !dst_li.is_empty() && !link_li.is_empty() {
      let host = carrier.make_host();
      let signal = NoopSignal;
      let pctx = PunchContext::new(
        &host,
        &signal,
        session_token,
        &local_prof,
        &remote_prof,
        udp_timeout,
      );
      let mut wrapped_li: Vec<C::Link> = link_li.into_iter().map(|l| carrier.wrap_udp(l)).collect();
      let cfg = UdpProbeCfg {
        target_cnt,
        burst_interval: BURST_INTERVAL,
        partial_grace: PARTIAL_GRACE,
        ping_per_tick,
      };
      if let Either::Right(Ok(found)) = select(
        stop.aborted(),
        probe_udp_link_li(&pctx, &mut wrapped_li, &dst_li, cfg),
      )
      .await
        && !stop.is_aborted()
      {
        let adder_opt = state.borrow().adder.clone();
        if let Some(adder) = adder_opt {
          let _ = adder.add_punched_path_li(found);
        } else {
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

/// Races all 4 active address-family lanes concurrently until the first lane punches cleanly,
/// leaving remaining lanes running in background [`DualPunchRace`] for multipath hot-upgrade.
pub async fn race_dual_stack_udp<C: BootCarrier>(
  carrier: C,
  prep: PreparedDualPunch,
  remote_prof: DualStackProfile,
  session_token: u64,
  udp_timeout: Duration,
) -> (Option<Vec<PunchedPath<C::Link>>>, DualPunchRace<C::Link>) {
  let state = Rc::new(RefCell::new(DualPunchState {
    ready_li: Vec::new(),
    pending_cnt: 0,
    adder: None,
  }));
  let notify = Rc::new(Notify::new());
  let stop = Rc::new(AbortSource::new());
  let mut guard = StopGuard {
    stop: Rc::clone(&stop),
    armed: true,
  };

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

  let coord = RaceCoord {
    state: Rc::clone(&state),
    notify: Rc::clone(&notify),
    stop: Rc::clone(&stop),
  };
  for (link_li, local_opt, remote_opt) in lane_li {
    if !link_li.is_empty()
      && let (Some(local_p), Some(remote_p)) = (local_opt, remote_opt)
      && !remote_p.candidate_li.is_empty()
    {
      state.borrow_mut().pending_cnt += 1;
      spawn_family_punch_lane(
        carrier.clone(),
        link_li,
        local_p,
        remote_p,
        session_token,
        udp_timeout,
        coord.clone(),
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

  guard.armed = false;
  let initial = {
    let mut st = state.borrow_mut();
    if st.ready_li.is_empty() {
      None
    } else {
      Some(take(&mut st.ready_li))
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

async fn send_carrier_ready<C: ControlChannel>(ctl: &C, local_use_tcp: bool) -> Result<()> {
  let payload = encode_payload_vec(&CarrierReady {
    use_tcp: local_use_tcp,
  })?;
  ctl
    .send(&ControlMsg::new(MSG_CARRIER_READY, 1, payload))
    .await?;
  Ok(())
}

async fn recv_carrier_ready<C: ControlChannel>(ctl: &C, io_timeout: Duration) -> Result<bool> {
  let peer = recv_ctl_kind(ctl, MSG_CARRIER_READY, io_timeout).await?;
  let peer_ready: CarrierReady = decode_payload(&peer.payload)?;
  Ok(peer_ready.use_tcp)
}

pub(crate) async fn exchange_carrier_ready<C: ControlChannel>(
  ctl: &C,
  local_use_tcp: bool,
  io_timeout: Duration,
) -> Result<bool> {
  send_carrier_ready(ctl, local_use_tcp).await?;
  let peer_use_tcp = recv_carrier_ready(ctl, io_timeout).await?;
  Ok(local_use_tcp || peer_use_tcp)
}

/// Exchanges dual-stack NAT profiles over `ctl` and applies optional peer address hints.
pub(crate) async fn exchange_remote_profile<Ctl: ControlChannel>(
  ctl: &Ctl,
  local_prof: &DualStackProfile,
  client_hint: Option<(IpAddr, &[u16])>,
  io_timeout: Duration,
) -> Result<DualStackProfile> {
  let signal = CtlPunchSignal::new(ctl);
  let mut remote_prof = timeout(io_timeout, exchange_dual_profile(&signal, local_prof, 1))
    .await
    .map_err(|_| Error::Timeout)??;

  if let Some((rip, port_li)) = client_hint
    && (is_public_ip(rip) || rip.is_loopback())
  {
    let slot = profile_slot_mut(&mut remote_prof, rip, true);
    inject_hint_into_profile(slot, rip, port_li, SERVER_GLARE_NONCE, 90, true);
  }
  Ok(remote_prof)
}

/// Server-side dual-stack UDP punch race that aborts early if the client already
/// switched to TCP (`MSG_CARRIER_READY { use_tcp: true }`, e.g. Happy Eyeballs).
#[expect(
  clippy::too_many_arguments,
  reason = "server race coordinates control channel, carrier, prep, remote profile, token, and timeouts"
)]
pub(crate) async fn race_server_udp_or_tcp<Ctl: ControlChannel, C: BootCarrier>(
  ctl: &Ctl,
  carrier: C,
  prep: PreparedDualPunch,
  remote_prof: DualStackProfile,
  session_token: u64,
  io_timeout: Duration,
  udp_timeout: Duration,
) -> Result<DualUdpOutcome<C::Link>> {
  enum Step<L: AsyncLink<SlabPage>> {
    RaceDone(Option<Vec<PunchedPath<L>>>, DualPunchRace<L>),
    PeerTcpAbort,
  }

  let mut ctl_fut = pin!(recv_carrier_ready(ctl, io_timeout));
  let step = {
    let mut race_fut = pin!(race_dual_stack_udp(
      carrier,
      prep,
      remote_prof.clone(),
      session_token,
      udp_timeout,
    ));
    match select(race_fut.as_mut(), ctl_fut.as_mut()).await {
      Either::Left((found, race)) => Step::RaceDone(found, race),
      Either::Right(peer_res) => {
        let peer_use_tcp = peer_res?;
        if peer_use_tcp {
          // Drop `race_fut` before awaiting `send_carrier_ready` so `StopGuard` aborts UDP lanes immediately.
          Step::PeerTcpAbort
        } else {
          let (found, race) = race_fut.await;
          send_carrier_ready(ctl, found.is_none()).await?;
          return if let Some(initial) = found {
            Ok((Some(initial), Some(race), remote_prof))
          } else {
            race.abort();
            Ok((None, None, remote_prof))
          };
        }
      }
    }
  };

  match step {
    Step::PeerTcpAbort => {
      send_carrier_ready(ctl, true).await?;
      Ok((None, None, remote_prof))
    }
    Step::RaceDone(found, race) => {
      send_carrier_ready(ctl, found.is_none()).await?;
      let peer_use_tcp = ctl_fut.await?;
      if !peer_use_tcp && let Some(initial) = found {
        Ok((Some(initial), Some(race), remote_prof))
      } else {
        race.abort();
        Ok((None, None, remote_prof))
      }
    }
  }
}

/// Exchanges dual-stack NAT profiles over `ctl`, injects SSH peer hints, and races 4-lane UDP punch.
#[expect(
  clippy::too_many_arguments,
  reason = "negotiation needs both endpoints' control/carrier, prep, hint, token, and timeouts"
)]
pub async fn run_dual_udp_negotiation<Ctl: ControlChannel, C: BootCarrier>(
  ctl: &Ctl,
  carrier: C,
  prep: PreparedDualPunch,
  client_hint: Option<(IpAddr, &[u16])>,
  session_token: u64,
  io_timeout: Duration,
  udp_timeout: Duration,
) -> Result<DualUdpOutcome<C::Link>> {
  let remote_prof = exchange_remote_profile(ctl, &prep.local_prof, client_hint, io_timeout).await?;

  let (found, race) = race_dual_stack_udp(
    carrier,
    prep,
    remote_prof.clone(),
    session_token,
    udp_timeout,
  )
  .await;
  let use_tcp = exchange_carrier_ready(ctl, found.is_none(), io_timeout).await?;
  if !use_tcp && let Some(initial) = found {
    Ok((Some(initial), Some(race), remote_prof))
  } else {
    race.abort();
    Ok((None, None, remote_prof))
  }
}

/// Binds fresh client UDP sockets across IPv4/IPv6 families present in `srv_udp_li`
/// and runs full bidirectional `PunchPacket` probing for seamless roaming recovery.
pub async fn roam_obfs_udp(
  srv_udp_li: &[LinkAddr],
  key: ObfsKey,
  dur: Duration,
) -> Vec<PunchedPath<ObfsLink<HioLink, SlabPage>>> {
  if srv_udp_li.is_empty() {
    return Vec::new();
  }
  let mut has_v4 = false;
  let mut has_v6 = false;
  for a in srv_udp_li {
    if let Ok(sa) = a.to_socket_addr() {
      if sa.is_ipv6() {
        has_v6 = true;
      } else {
        has_v4 = true;
      }
    }
  }

  let carrier = ObfsCarrier::client(key);
  let mut wrapped_li = Vec::new();
  if has_v4
    && let Ok(li) = HioUdpLink::bind_pool(SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0), 2)
  {
    wrapped_li.extend(li.into_iter().map(|l| carrier.wrap_udp(l)));
  }
  if has_v6
    && let Ok(li) = HioUdpLink::bind_pool(SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0), 2)
  {
    wrapped_li.extend(li.into_iter().map(|l| carrier.wrap_udp(l)));
  }
  if wrapped_li.is_empty() {
    return Vec::new();
  }

  let host = carrier.make_host();
  let signal = NoopSignal;
  let local_prof = PunchProfile::new(NatType::PortRestricted, 0, CLIENT_GLARE_NONCE, Vec::new());
  let remote_prof = PunchProfile::new(NatType::PortRestricted, 0, SERVER_GLARE_NONCE, Vec::new());
  let pctx = PunchContext::new(
    &host,
    &signal,
    key.session_id(),
    &local_prof,
    &remote_prof,
    dur,
  );
  let cfg = UdpProbeCfg {
    target_cnt: 1,
    burst_interval: BURST_INTERVAL,
    partial_grace: Duration::from_millis(80),
    ping_per_tick: srv_udp_li.len().clamp(1, 8),
  };
  probe_udp_link_li(&pctx, &mut wrapped_li, srv_udp_li, cfg)
    .await
    .unwrap_or_default()
}
