//! SSH-assisted roaming recovery.
//!
//! A punched UDP path dies when either NAT mapping expires or the client changes networks.
//! The data plane then has no way to learn the peer's *new* addresses: every retry targets
//! candidates captured at bootstrap time. SSH survives because it is an ordinary outbound
//! TCP connection that the local stack re-routes, so it is the one control channel that still
//! works in a hostile network. This module reopens it, re-runs the bootstrap handshake to
//! exchange fresh punch profiles, and hands the resulting lanes back to the live session.

use std::{
  net::{IpAddr, Ipv4Addr, SocketAddr},
  path::{Path, PathBuf},
  rc::Rc,
  time::Duration,
};

use hio::{spawn_local, time::timeout};
use mpath_boot::{
  CLIENT_GLARE_NONCE, ObfsCarrier, TcpPunchCand, bind_multi_lane_udp_pool, dial_mux_tcp_any,
  inject_peer_hint_into_prepared, obfs_tcp_sim_open, prepare_dual_stack_punch, prepare_tcp_punch,
  race_dual_stack_udp,
};
use mpath_codec::{decode_exact, encode_to_vec};
use mpath_ctl::{ControlChannel, ControlMsg, PeerEndpoint};
use mpath_hio::{HioLink, HioMpPathAdder, SlabPage};
use mpath_link::LinkAddr;
use mpath_obfs::{ObfsKey, ObfsLink};
use mpath_punch::{DualStackProfile, PunchedPath};
use mpath_ssh::{
  HostKeyPolicy, SshAuthConfig, SshClient, SshControlChannel, SshTarget, shell_quote,
};

use crate::{
  Error, Result,
  ipc::SessionMode,
  proto::{
    BbbSetupAck, BbbSetupReq, BbbTcpPunchAck, BbbTcpPunchReq, MSG_BBB_SETUP, MSG_BBB_SETUP_ACK,
    MSG_BBB_TCP_PUNCH, MSG_BBB_TCP_PUNCH_ACK, decode_vered, encode_vered,
  },
  shell_quote_bin,
};

/// Standby lane budget: one TCP connection per peer endpoint (IPv4 and IPv6).
const TCP_LANE_MAX: usize = 2;
/// Direct dial budget for a background standby lane.
const TCP_LANE_DIAL_TIMEOUT: Duration = Duration::from_secs(6);

/// Establishes TCP standby lanes toward the peer's shared TCP ports.
///
/// TCP is a reliable carrier, so the scheduler parks these lanes in `Standby` and only sends
/// on them when no healthy UDP path fits. Creating them during a *healthy* bootstrap, instead
/// of only after UDP has already failed, removes the punch cost from the failover path and
/// makes the full carrier set visible in `bbb --status`.
pub fn spawn_tcp_lane(
  adder: HioMpPathAdder<ObfsLink<HioLink, SlabPage>>,
  tcp_sa_li: &[SocketAddr],
  key: ObfsKey,
) {
  for sa in tcp_sa_li.iter().copied().take(TCP_LANE_MAX) {
    let adder = adder.clone();
    spawn_local(async move {
      match dial_mux_tcp_any(&[sa], key, TCP_LANE_DIAL_TIMEOUT).await {
        Ok(path) => {
          if let Err(err) = adder.add_punched_path(path) {
            log::debug!("bbb: tcp standby lane {sa} rejected: {err}");
          }
        }
        Err(err) => log::debug!("bbb: tcp standby lane {sa} unavailable: {err}"),
      }
    })
    .detach();
  }
}

/// One punched lane ready to be added to a live session.
pub type ReconnectPath = PunchedPath<ObfsLink<HioLink, SlabPage>>;

/// Everything needed to re-run the bootstrap handshake without user input.
#[derive(Clone, Debug)]
pub struct ReconnectCtx {
  pub host: String,
  pub user: Option<String>,
  pub ssh_port: Option<u16>,
  pub identity_opt: Option<PathBuf>,
  pub host_key_policy: HostKeyPolicy,
  pub auth_cfg: SshAuthConfig,
  pub remote_bin: String,
  pub sock: Option<PathBuf>,
  pub port_cnt: u16,
  pub daemon_idle_sec: u64,
  pub timeout_sec: u64,
  pub tcp_only: bool,
  pub mode: SessionMode,
}

impl ReconnectCtx {
  fn target(&self) -> SshTarget {
    SshTarget::resolve(
      &self.host,
      self.user.as_deref(),
      self.ssh_port,
      self.identity_opt.as_deref(),
      Some(self.host_key_policy),
    )
  }
}

/// Fresh candidates and lanes produced by one recovery round trip.
pub struct Recovered {
  pub path_li: Vec<ReconnectPath>,
  pub srv_udp_li: Vec<LinkAddr>,
  pub tcp_sa_li: Vec<SocketAddr>,
  /// True when the peer had lost the session, so the existing paths can never carry traffic.
  pub recreated: bool,
}

/// Opens an SSH connection and handshakes `MPCTL1` with `<remote-bin> --serve-session`.
pub(crate) async fn open_serve_session_ctl(
  target: &SshTarget,
  auth_cfg: &SshAuthConfig,
  remote_bin: &str,
  sock: Option<&Path>,
  port_cnt: u16,
  daemon_idle_sec: u64,
) -> Result<(Rc<SshControlChannel>, IpAddr)> {
  let ssh = SshClient::connect(target, auth_cfg).await?;
  let peer_ip = ssh.remote_ip();
  let mut remote_cmd = shell_quote_bin(remote_bin);
  remote_cmd.push_str(" --serve-session");
  if let Some(sock) = sock {
    remote_cmd.push_str(&format!(" --sock {}", shell_quote(&sock.to_string_lossy())));
  }
  remote_cmd.push_str(&format!(
    " --ports {port_cnt} --daemon-idle {daemon_idle_sec}"
  ));
  let chan = ssh.exec(&remote_cmd).await?;
  let ep = PeerEndpoint::ssh(format!("{}@{}", target.user, target.host).as_bytes());
  let ctl = SshControlChannel::handshake(chan, ep, remote_bin.to_owned()).await?;
  Ok((Rc::new(ctl), peer_ip))
}

/// Runs synchronized TCP simultaneous open over `ctl` and returns the connected obfuscated lane.
pub(crate) async fn tcp_sim_open_path(
  ctl: &SshControlChannel,
  req_id: u32,
  peer_ip: IpAddr,
  key: ObfsKey,
  ack_timeout: Duration,
  open_timeout: Duration,
) -> Result<ReconnectPath> {
  let prep = prepare_tcp_punch(peer_ip, CLIENT_GLARE_NONCE).await;
  let req = BbbTcpPunchReq {
    uuid: *key.uuid(),
    peer_visible_ip: Some(peer_ip),
    cand_byte_li: encode_to_vec(&prep.cand, 256)?,
  };
  ctl
    .send(&ControlMsg::new(
      MSG_BBB_TCP_PUNCH,
      req_id,
      encode_vered(&req)?,
    ))
    .await?;
  let ack_msg = timeout(ack_timeout, ctl.recv())
    .await
    .map_err(|_| Error::Timeout)??;
  if ack_msg.kind != MSG_BBB_TCP_PUNCH_ACK {
    return Err(Error::Remote(
      "unexpected tcp punch acknowledgement from server".into(),
    ));
  }
  let ack: BbbTcpPunchAck = decode_vered(&ack_msg.payload)?;
  if !ack.ok {
    return Err(Error::Remote(ack.err_msg));
  }
  let srv_cand: TcpPunchCand = decode_exact(&ack.cand_byte_li)?;
  let (tcp, remote, rtt) =
    obfs_tcp_sim_open(prep.local_bind, &srv_cand.addr_li, key, true, open_timeout).await?;
  Ok(PunchedPath {
    link: ObfsLink::new(HioLink::Tcp(tcp), key, true),
    remote,
    rtt,
  })
}

/// Opens a fresh SSH control channel and recovers lanes toward the peer.
///
/// Bounded by the caller: a black-holed network must not leave a recovery task pinned forever.
pub async fn reconnect_over_ssh(ctx: &ReconnectCtx, key: ObfsKey) -> Result<Recovered> {
  // A recovery always pays for a fresh SSH login: the control channel from the bootstrap is
  // closed as soon as the session is handed off, so a bbb session never keeps an sshd child
  // (or a TCP connection that a hostile NAT may have silently killed) alive for its lifetime.
  let target = ctx.target();
  let (ctl, peer_ip) = open_serve_session_ctl(
    &target,
    &ctx.auth_cfg,
    &ctx.remote_bin,
    ctx.sock.as_deref(),
    ctx.port_cnt,
    ctx.daemon_idle_sec,
  )
  .await?;

  let prep_opt = if ctx.tcp_only {
    None
  } else {
    let pool = bind_multi_lane_udp_pool(false, usize::from(ctx.port_cnt).clamp(1, 8), None)?;
    let hint = if peer_ip.is_unspecified() {
      None
    } else {
      Some(peer_ip)
    };
    let mut prep = prepare_dual_stack_punch(pool, CLIENT_GLARE_NONCE, hint).await;
    if !peer_ip.is_unspecified() {
      inject_peer_hint_into_prepared(&mut prep, peer_ip, CLIENT_GLARE_NONCE);
    }
    Some(prep)
  };
  let client_prof_byte_li = match prep_opt {
    Some(ref prep) => encode_to_vec(&prep.local_prof, 256)?,
    None => Vec::new(),
  };

  let req = BbbSetupReq {
    uuid: *key.uuid(),
    mode: ctx.mode.clone(),
    idle_timeout_sec: ctx.timeout_sec,
    port_cnt: ctx.port_cnt,
    tcp_only: ctx.tcp_only,
    peer_visible_ip: if peer_ip.is_unspecified() {
      None
    } else {
      Some(peer_ip)
    },
    client_prof_byte_li,
    rebootstrap: true,
  };
  ctl
    .send(&ControlMsg::new(MSG_BBB_SETUP, 3, encode_vered(&req)?))
    .await?;
  let ack_msg = timeout(SETUP_ACK_TIMEOUT, ctl.recv())
    .await
    .map_err(|_| Error::Timeout)??;
  if ack_msg.kind != MSG_BBB_SETUP_ACK {
    return Err(Error::Remote("unexpected setup ack during recovery".into()));
  }
  let ack: BbbSetupAck = decode_vered(&ack_msg.payload)?;
  if !ack.ok {
    return Err(Error::Remote(ack.err_msg));
  }
  let server_prof: DualStackProfile = decode_exact(&ack.server_prof_byte_li)?;
  let srv_udp_li = mpath_boot::extract_udp_addr_li(&server_prof);
  let tcp_sa_li = mpath_boot::extract_tcp_addr_li(
    &server_prof,
    if peer_ip.is_unspecified() {
      None
    } else {
      Some(peer_ip)
    },
    ack.tcp_v4_port,
    ack.tcp_v6_port,
  );

  let path_li = match prep_opt {
    Some(prep) => {
      let (found, race) = race_dual_stack_udp(
        ObfsCarrier::client(key),
        prep,
        server_prof.clone(),
        key.session_id(),
        UDP_PUNCH_TIMEOUT,
      )
      .await;
      match found {
        Some(path_li) => {
          // Lanes still racing attach to the live session through its own adder; stop them here
          // so the session, not this task, owns their lifetime.
          race.abort();
          path_li
        }
        None => {
          race.abort();
          Vec::new()
        }
      }
    }
    None => Vec::new(),
  };

  let path_li = if path_li.is_empty() {
    tcp_fallback(&ctl, peer_ip, &tcp_sa_li, key).await?
  } else {
    path_li
  };
  let _ = ctl.close().await;

  if path_li.is_empty() {
    return Err(Error::Timeout);
  }
  Ok(Recovered {
    path_li,
    srv_udp_li,
    tcp_sa_li,
    recreated: ack.recreated,
  })
}

/// Direct TCP dial, then synchronized open over the control channel for symmetric NATs.
async fn tcp_fallback(
  ctl: &SshControlChannel,
  peer_ip: IpAddr,
  tcp_sa_li: &[SocketAddr],
  key: ObfsKey,
) -> Result<Vec<ReconnectPath>> {
  let peer_ip = if peer_ip.is_unspecified() {
    IpAddr::V4(Ipv4Addr::LOCALHOST)
  } else {
    peer_ip
  };
  if !tcp_sa_li.is_empty()
    && let Ok(path) = dial_mux_tcp_any(tcp_sa_li, key, TCP_DIAL_TIMEOUT).await
  {
    return Ok(vec![path]);
  }
  let path = tcp_sim_open_path(
    ctl,
    4,
    peer_ip,
    key,
    SETUP_ACK_TIMEOUT,
    TCP_SIM_OPEN_TIMEOUT,
  )
  .await?;
  Ok(vec![path])
}

/// Waits for the bootstrap ack over a slow link.
const SETUP_ACK_TIMEOUT: Duration = Duration::from_secs(12);
/// Punched lanes survive ~`2 * RTT` of adverse network, so budget well above LAN values.
const UDP_PUNCH_TIMEOUT: Duration = Duration::from_secs(4);
const TCP_DIAL_TIMEOUT: Duration = Duration::from_secs(5);
const TCP_SIM_OPEN_TIMEOUT: Duration = Duration::from_secs(8);
