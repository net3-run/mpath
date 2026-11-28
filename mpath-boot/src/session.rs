use std::{
  net::{IpAddr, Ipv4Addr, SocketAddr},
  pin::pin,
  time::Duration,
};

use mpath_core::{MpConfig, Role};
use mpath_ctl::ControlChannel;
use mpath_link::{AsyncLink, LinkAddr};
use mpath_nat::NatType;
use mpath_obfs::{ObfsKey, ObfsLink};
use mpath_pubip::is_public_ip;
use mpath_punch::{
  BOTH_EASY_SYM_SOCKET_CNT, DualStackProfile, NoopSignal, PunchContext, PunchMethod, PunchPacket,
  PunchProfile, SPRAY_PORT_CNT, SYM_SOCKET_CNT, UdpProbeCfg, build_family_dst_li, probe_udp_links,
  same_ip_family, select_punch_method,
};
use mpath_qio::{QioLink, QioMpConn, QioMpMux, QioUdpLink, SlabPage};
use qio::{Either, select, spawn_local, tcp::TcpListener, time::sleep};

use crate::{
  Error, Result,
  carrier::{BootCarrier, ObfsCarrier},
  pool::{
    BoundUdpPool, PreparedDualPunch, inject_hint_into_profile, local_port_li,
    prepare_dual_stack_punch,
  },
  race::{
    DualPunchRace, SERVER_GLARE_NONCE, race_dual_stack_udp, recv_ctl_kind, run_dual_udp_negotiation,
  },
  tcp::{
    MSG_TCP_PUNCH_REQ, accept_server_tcp, client_tcp_punch, dial_mux_tcp_any, dial_server_tcp,
    server_tcp_punch,
  },
};

/// Configuration governing full-power 4-lane UDP + TCP fallback bootstrap.
#[derive(Clone, Debug)]
pub struct BootCfg {
  pub port_cnt: usize,
  pub tcp_conn_cnt: usize,
  pub tcp_only: bool,
  pub io_timeout: Duration,
  pub udp_punch_timeout: Duration,
  pub mp_cfg: MpConfig,
}

impl Default for BootCfg {
  fn default() -> Self {
    Self {
      port_cnt: 4,
      tcp_conn_cnt: 1,
      tcp_only: false,
      io_timeout: Duration::from_secs(15),
      udp_punch_timeout: Duration::from_millis(2500),
      mp_cfg: MpConfig::default(),
    }
  }
}

/// Live multipath connection paired with its background multi-lane hot-upgrader
/// ([`DualPunchRace`]). Keeping `BootConn` alive ensures slower address families
/// (`v4` / `v6` / private / overlay) automatically hot-add into `conn`.
pub struct BootConn<L: AsyncLink<SlabPage>> {
  pub conn: QioMpConn<L>,
  race: Option<DualPunchRace<L>>,
  pub remote_prof: DualStackProfile,
}

impl<L: AsyncLink<SlabPage> + 'static> BootConn<L> {
  #[must_use]
  pub fn from_conn(conn: QioMpConn<L>) -> Self {
    Self {
      conn,
      race: None,
      remote_prof: DualStackProfile::default(),
    }
  }

  #[must_use]
  pub fn conn(&self) -> &QioMpConn<L> {
    &self.conn
  }

  /// Splits into the underlying [`QioMpConn`] and background [`DualPunchRace`] guard.
  #[must_use]
  pub fn into_parts(self) -> (QioMpConn<L>, Option<DualPunchRace<L>>, DualStackProfile) {
    (self.conn, self.race, self.remote_prof)
  }

  /// Stops any remaining background punch lanes explicitly.
  pub fn abort_race(&self) {
    if let Some(ref race) = self.race {
      race.abort();
    }
  }
}

/// Peer endpoint identity and handshake tokens passed to [`boot_client_p2p`] and [`boot_server_p2p`].
#[derive(Clone, Debug)]
pub struct PeerBootSpec {
  pub peer_ip: Option<IpAddr>,
  pub peer_udp_port_li: Vec<u16>,
  pub peer_tcp_port: u16,
  pub session_token: u64,
  pub tcp_auth_tok: [u8; 32],
}

/// RFC 8305 style head start: the TCP fallback starts dialing shortly after
/// the first UDP attempt instead of waiting for the whole punch window.
const HAPPY_EYEBALLS_TCP_DELAY: Duration = Duration::from_millis(200);

/// TCP simultaneous open without a second direct dial, used once a racing
/// direct dial has already failed.
async fn client_tcp_punch_only<Ctl: ControlChannel, C: BootCarrier>(
  ctl: &Ctl,
  carrier: C,
  peer: &PeerBootSpec,
  cfg: &BootCfg,
) -> Result<Vec<mpath_punch::PunchedPath<C::Link>>> {
  let Some(rip) = peer.peer_ip else {
    return Err(Error::Protocol);
  };
  if peer.peer_tcp_port == 0 {
    return Err(Error::Timeout);
  }
  client_tcp_punch(
    ctl,
    carrier,
    rip,
    peer.peer_tcp_port,
    peer.session_token,
    cfg.io_timeout,
  )
  .await
}

/// Serial direct-TCP -> simultaneous-open fallback shared by `tcp_only` and
/// the case where UDP negotiation produced no path.
async fn client_tcp_fallback<Ctl: ControlChannel, C: BootCarrier>(
  ctl: &Ctl,
  carrier: C,
  peer: &PeerBootSpec,
  cfg: &BootCfg,
) -> Result<Vec<mpath_punch::PunchedPath<C::Link>>> {
  let Some(rip) = peer.peer_ip else {
    return Err(Error::Protocol);
  };
  if peer.peer_tcp_port == 0 {
    return Err(Error::Timeout);
  }
  match dial_server_tcp(
    &carrier,
    SocketAddr::new(rip, peer.peer_tcp_port),
    cfg.tcp_conn_cnt.max(1),
    cfg.io_timeout,
    peer.tcp_auth_tok,
  )
  .await
  {
    Ok(found) => Ok(found),
    Err(_) => {
      client_tcp_punch(
        ctl,
        carrier,
        rip,
        peer.peer_tcp_port,
        peer.session_token,
        cfg.io_timeout,
      )
      .await
    }
  }
}

/// Client-side 1-to-1 full-power bootstrap over any [`ControlChannel`] (used by `msync`
/// and standalone P2P callers). Races 4-lane UDP punch (`Cone`, `SymToCone`, `BothEasySym`),
/// hot-adds remaining families in background, and falls back through direct TCP -> TCP simultaneous open.
pub async fn boot_client_p2p<Ctl: ControlChannel, C: BootCarrier>(
  ctl: &Ctl,
  carrier: C,
  prep_opt: Option<PreparedDualPunch>,
  peer: &PeerBootSpec,
  cfg: &BootCfg,
) -> Result<BootConn<C::Link>> {
  let mut punch_race = None;
  let (final_path_li, remote_prof) = if cfg.tcp_only {
    (
      client_tcp_fallback(ctl, carrier, peer, cfg).await?,
      DualStackProfile::default(),
    )
  } else if let Some(prep) = prep_opt {
    // Happy Eyeballs: the direct-TCP dial waits only a short head start, so a
    // UDP-blocked path falls back in ~200 ms instead of the full punch window.
    let carrier_tcp = carrier.clone();
    let peer_ip = peer.peer_ip;
    let peer_tcp_port = peer.peer_tcp_port;
    let tcp_auth_tok = peer.tcp_auth_tok;
    let tcp_cnt = cfg.tcp_conn_cnt.max(1);
    let io_timeout = cfg.io_timeout;
    let mut tcp_join = spawn_local(async move {
      sleep(HAPPY_EYEBALLS_TCP_DELAY).await;
      let Some(rip) = peer_ip else {
        return Err(Error::Protocol);
      };
      if peer_tcp_port == 0 {
        return Err(Error::Timeout);
      }
      dial_server_tcp(
        &carrier_tcp,
        SocketAddr::new(rip, peer_tcp_port),
        tcp_cnt,
        io_timeout,
        tcp_auth_tok,
      )
      .await
    });
    let udp = run_dual_udp_negotiation(
      ctl,
      carrier.clone(),
      prep,
      peer
        .peer_ip
        .map(|ip| (ip, peer.peer_udp_port_li.as_slice())),
      peer.session_token,
      cfg.io_timeout,
      cfg.udp_punch_timeout,
    );
    let mut udp = pin!(udp);
    let mut tcp_done = false;
    loop {
      if tcp_done {
        // The racing TCP dial failed; keep waiting for UDP rather than
        // cancelling a punch that may still succeed.
        match udp.as_mut().await {
          Ok((Some(found), race, prof)) => {
            punch_race = race;
            break (found, prof);
          }
          Ok((None, ..)) => {
            break (
              client_tcp_punch_only(ctl, carrier, peer, cfg).await?,
              DualStackProfile::default(),
            );
          }
          Err(err) => return Err(err),
        }
      }
      match select(udp.as_mut(), &mut tcp_join).await {
        Either::Left(Ok((Some(found), race, prof))) => {
          tcp_join.cancel();
          punch_race = race;
          break (found, prof);
        }
        Either::Left(Ok((None, ..))) => match tcp_join.await {
          Ok(Ok(found)) => break (found, DualStackProfile::default()),
          _ => {
            break (
              client_tcp_punch_only(ctl, carrier, peer, cfg).await?,
              DualStackProfile::default(),
            );
          }
        },
        Either::Left(Err(err)) => match tcp_join.await {
          Ok(Ok(found)) => break (found, DualStackProfile::default()),
          _ => {
            // Preserve the negotiation error instead of masking it behind a
            // second, redundant direct dial.
            client_tcp_punch_only(ctl, carrier, peer, cfg).await?;
            return Err(err);
          }
        },
        Either::Right(Ok(Ok(found))) => break (found, DualStackProfile::default()),
        Either::Right(_) => tcp_done = true,
      }
    }
  } else {
    (
      client_tcp_fallback(ctl, carrier, peer, cfg).await?,
      DualStackProfile::default(),
    )
  };

  let conn = QioMpConn::from_punched(Role::Client, final_path_li, cfg.mp_cfg.clone())?;
  if let Some(ref race) = punch_race {
    race.attach_conn(&conn);
  }
  Ok(BootConn {
    conn,
    race: punch_race,
    remote_prof,
  })
}

/// Server-side 1-to-1 full-power bootstrap over any [`ControlChannel`] (used by `msync`
/// and standalone P2P callers).
pub async fn boot_server_p2p<Ctl: ControlChannel, C: BootCarrier>(
  ctl: &Ctl,
  carrier: C,
  pool_opt: Option<BoundUdpPool>,
  tcp_listener: TcpListener,
  peer: &PeerBootSpec,
  cfg: &BootCfg,
) -> Result<BootConn<C::Link>> {
  let (path_li, punch_race, remote_prof) = if cfg.tcp_only {
    (None, None, DualStackProfile::default())
  } else if let Some(pool) = pool_opt {
    let mut prep = prepare_dual_stack_punch(pool, SERVER_GLARE_NONCE, peer.peer_ip).await;
    if let Some(vis_ip) = peer.peer_ip {
      if is_public_ip(vis_ip) || vis_ip.is_loopback() {
        let port_li = match vis_ip {
          IpAddr::V4(_) => local_port_li(&prep.pub_v4_li),
          IpAddr::V6(_) => local_port_li(&prep.pub_v6_li),
        };
        let prof = match vis_ip {
          IpAddr::V4(_) => &mut prep.local_prof.v4,
          IpAddr::V6(_) => &mut prep.local_prof.v6,
        };
        inject_hint_into_profile(prof, vis_ip, &port_li, SERVER_GLARE_NONCE, 90, true);
      } else {
        let port_li = match vis_ip {
          IpAddr::V4(_) => local_port_li(&prep.priv_v4_li),
          IpAddr::V6(_) => local_port_li(&prep.priv_v6_li),
        };
        let prof = match vis_ip {
          IpAddr::V4(_) => &mut prep.local_prof.private_v4,
          IpAddr::V6(_) => &mut prep.local_prof.private_v6,
        };
        inject_hint_into_profile(prof, vis_ip, &port_li, SERVER_GLARE_NONCE, 100, false);
      }
    }
    run_dual_udp_negotiation(
      ctl,
      carrier.clone(),
      prep,
      None,
      peer.session_token,
      cfg.io_timeout,
      cfg.udp_punch_timeout,
    )
    .await?
  } else {
    (None, None, DualStackProfile::default())
  };

  let final_path_li = match path_li {
    Some(found) => found,
    None => {
      let tcp_cnt = cfg.tcp_conn_cnt.max(1);
      let direct_fut = accept_server_tcp(
        &carrier,
        tcp_listener,
        tcp_cnt,
        cfg.io_timeout,
        peer.tcp_auth_tok,
      );
      let req_fut = recv_ctl_kind(ctl, MSG_TCP_PUNCH_REQ, cfg.io_timeout);
      match select(direct_fut, req_fut).await {
        Either::Left(res) => res?,
        Either::Right(req_res) => {
          req_res?;
          let peer_ip = peer.peer_ip.unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
          server_tcp_punch(ctl, carrier, peer_ip, peer.session_token, cfg.io_timeout).await?
        }
      }
    }
  };

  let conn = QioMpConn::from_punched(Role::Server, final_path_li, cfg.mp_cfg.clone())?;
  if let Some(ref race) = punch_race {
    race.attach_conn(&conn);
  }
  Ok(BootConn {
    conn,
    race: punch_race,
    remote_prof,
  })
}

/// Shared-daemon client bootstrap over obfuscated 4-lane UDP (`race_dual_stack_udp` with full
/// `SymToCone` / `BothEasySym` / `Cone` strategies + background multipath hot-add) and raced
/// multi-address `dial_mux_tcp_any` fallback.
pub async fn boot_mux_client(
  prep: PreparedDualPunch,
  remote_prof: DualStackProfile,
  tcp_addr_li: &[SocketAddr],
  key: ObfsKey,
  cfg: &BootCfg,
) -> Result<BootConn<ObfsLink<QioLink, SlabPage>>> {
  let carrier = ObfsCarrier::client(key);
  let mut race_opt = None;
  let initial_opt = if !cfg.tcp_only {
    let (found, race) = race_dual_stack_udp(
      carrier,
      prep,
      remote_prof.clone(),
      key.session_id(),
      cfg.udp_punch_timeout,
    )
    .await;
    if found.is_some() {
      race_opt = Some(race);
    } else {
      race.abort();
    }
    found
  } else {
    None
  };

  let path_li = match initial_opt {
    Some(found) => found,
    None => vec![dial_mux_tcp_any(tcp_addr_li, key, cfg.io_timeout).await?],
  };

  let conn = QioMpConn::from_punched(Role::Client, path_li, cfg.mp_cfg.clone())?;
  if let Some(ref race) = race_opt {
    race.attach_conn(&conn);
  }
  Ok(BootConn {
    conn,
    race: race_opt,
    remote_prof,
  })
}

/// Fires family-matched, NAT-aware obfuscated `PunchPacket::Ping` bursts from [`QioMpMux`]
/// shared sockets toward `client_prof` (`Cone`, `SymToCone` stride, and `BothEasySym` targets).
pub fn mux_daemon_spray(
  mux: &QioMpMux,
  session_id: u64,
  server_prof: &DualStackProfile,
  client_prof: &DualStackProfile,
) {
  let local_udp_li = mux.udp_addr_li();
  if local_udp_li.is_empty() {
    return;
  }
  let mut dst_li: Vec<LinkAddr> = Vec::new();
  let lane_pairs = [
    (&server_prof.v4, &client_prof.v4, 64usize),
    (&server_prof.v6, &client_prof.v6, 16usize),
    (&server_prof.private_v4, &client_prof.private_v4, 16usize),
    (&server_prof.private_v6, &client_prof.private_v6, 16usize),
  ];
  let fallback_srv = PunchProfile::new(NatType::FullCone, 0, SERVER_GLARE_NONCE, Vec::new());
  for (srv_opt, cli_opt, spray_cnt) in lane_pairs {
    let Some(cli_p) = cli_opt else {
      continue;
    };
    let srv_p = srv_opt.as_ref().unwrap_or(&fallback_srv);
    let (lane_dst, _) = build_family_dst_li(srv_p, cli_p, spray_cnt, 32);
    for addr in lane_dst {
      if addr.port_hint != 0 && !dst_li.contains(&addr) {
        dst_li.push(addr);
      }
    }
  }
  if dst_li.is_empty() {
    return;
  }
  let mut seq = 0u32;
  for (udp_idx, &local_addr) in local_udp_li.iter().enumerate() {
    let mut sent_for_sock = 0usize;
    // Every socket used to start at index 0 and stop after 32, so ports past
    // the first 32 were never sprayed. Rotate the window per socket instead.
    let start = (udp_idx * 32) % dst_li.len();
    for offset in 0..dst_li.len() {
      let dst = dst_li[(start + offset) % dst_li.len()];
      if !same_ip_family(local_addr, dst) {
        continue;
      }
      seq = seq.wrapping_add(1);
      let pkt = PunchPacket::ping(session_id, SERVER_GLARE_NONCE, seq);
      let _ = mux.send_punch(session_id, udp_idx, dst, pkt);
      sent_for_sock += 1;
      if sent_for_sock >= 32 {
        break;
      }
    }
  }
}

/// Runs server-side symmetric NAT spray (`84` / `25` sockets) for `mux` when the daemon host
/// sits behind symmetric IPv4 NAT, attaching the winning [`QioUdpLink`] directly into `mux`.
pub async fn run_mux_sym_server_punch(
  mux: &QioMpMux,
  key: ObfsKey,
  server_prof: &DualStackProfile,
  client_prof: &DualStackProfile,
  dur: Duration,
) {
  let (Some(srv_v4), Some(cli_v4)) = (&server_prof.v4, &client_prof.v4) else {
    return;
  };
  let method = select_punch_method(srv_v4.nat, cli_v4.nat);
  if !srv_v4.nat.is_symmetric() && method != PunchMethod::BothEasySym {
    return;
  }
  let (dst_li, ping_per_tick) = build_family_dst_li(srv_v4, cli_v4, SPRAY_PORT_CNT, 32);
  if dst_li.is_empty() {
    return;
  }
  let want_cnt = if method == PunchMethod::BothEasySym {
    BOTH_EASY_SYM_SOCKET_CNT
  } else {
    SYM_SOCKET_CNT
  };
  let Ok(udp_li) = QioUdpLink::bind_pool(
    SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0),
    want_cnt,
  ) else {
    return;
  };
  // Start probe traffic halfway through its 40-bit sequence space. Each probe
  // link keeps its own random sender id, so the base only separates probe
  // counters from session counters on the same sender.
  const SYM_PROBE_SEQ_BASE: u64 = 1u64 << 39;
  let carrier = ObfsCarrier::server(key);
  let mut wrapped_li: Vec<ObfsLink<QioLink, SlabPage>> = udp_li
    .into_iter()
    .map(|l| carrier.wrap_udp(l).with_tx_ctr(SYM_PROBE_SEQ_BASE))
    .collect();
  let host = carrier.make_host();
  let signal = NoopSignal;
  let pctx = PunchContext::new(&host, &signal, key.session_id(), srv_v4, cli_v4, dur);
  let cfg = UdpProbeCfg {
    target_cnt: 1,
    burst_interval: Duration::from_millis(25),
    partial_grace: Duration::from_millis(120),
    ping_per_tick,
  };
  if let Ok(found) = probe_udp_links(&pctx, &mut wrapped_li, &dst_li, cfg).await {
    for path in found {
      if let QioLink::Udp(udp) = path.link.into_inner() {
        let _ = mux.attach_udp_link(key.session_id(), udp, path.remote);
      }
    }
  }
}
