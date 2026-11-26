use std::{
  cell::RefCell,
  collections::VecDeque,
  env, fs,
  net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket as StdUdpSocket},
  path::{Component, Path as FsPath, PathBuf},
  rc::Rc,
  time::{Duration, Instant},
};

use autozstd::Level;
use blake3::Hash as Blake3Hash;
use ihash::hash64;
use mpath_cc::CongestionMode;
use mpath_codec::{
  Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer, decode_vec_bounded,
  encode_slice,
};
use mpath_core::Role;
use mpath_ctl::{ControlChannel, ControlMsg, decode_payload, encode_payload_vec};
use mpath_link::{LinkAddr, LinkId};
use mpath_link_tcp::TcpLink;
use mpath_nat::NatType;
use mpath_punch::{
  Candidate, CtlPunchSignal, Either, GlareRole, PunchContext, PunchCoordinator, PunchHost,
  PunchMethod, PunchProfile, PunchedPath, Result as PunchResult, select2,
};
use mpath_punch_cone::ConePuncher;
use mpath_punch_sym::SymPuncher;
use mpath_punch_tcp::TcpPuncher;
use mpath_qio::{QioLink, QioMpConn, QioPunchHost, QioUdpLink, SlabPage};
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
  auth::StandaloneSecretAuth,
  engine::{
    MAX_TCP_CONN_CNT, MAX_UDP_PORT_CNT, SyncConfig, SyncStats, run_client_conn, serve_conn,
  },
  model::{Path as WillowPath, derive_key},
  proto::{ConflictPolicy, SyncMode},
};

/// Control message announcing sync session parameters over `mpath_ctl`.
pub const MSG_SYNC_SETUP: u16 = 0x8100;
/// Control message confirming bound UDP/TCP ports from the server side.
pub const MSG_SYNC_SETUP_ACK: u16 = 0x8101;
/// Control message agreeing on UDP vs TCP multipath carrier after punch.
pub const MSG_SYNC_TCP_READY: u16 = 0x8102;

const DEFAULT_PUNCH_TIMEOUT: Duration = Duration::from_millis(2500);
const CLIENT_GLARE_NONCE: u64 = 2;
const SERVER_GLARE_NONCE: u64 = 1;
const MAX_TCP_ACCEPT_ATTEMPT_CNT: usize = 16;
const MAX_EXCLUDE_RULE_CNT: usize = 1024;
const DOMAIN_PUNCH_TOKEN: &str = "mpath/sync-punch-token/v1";
const DOMAIN_TCP_AUTH: &str = "mpath/sync-tcp-auth/v1";

struct AbortOnDrop(Rc<AbortSource>);

impl Drop for AbortOnDrop {
  fn drop(&mut self) {
    self.0.abort();
  }
}

/// Converts [`autozstd::Level`] into its wire-serializable tag.
#[cfg(feature = "cli")]
#[must_use]
pub const fn level_to_u8(level: Option<Level>) -> Option<u8> {
  match level {
    None => None,
    Some(Level::Fastest) => Some(1),
    Some(Level::Fast) => Some(2),
    Some(Level::Balanced) => Some(3),
    Some(Level::Strong) => Some(4),
    Some(Level::Best) => Some(5),
  }
}

/// Parses a wire compression level tag back into [`autozstd::Level`].
pub fn u8_to_level(val: Option<u8>) -> Result<Option<Level>> {
  match val {
    None => Ok(None),
    Some(1) => Ok(Some(Level::Fastest)),
    Some(2) => Ok(Some(Level::Fast)),
    Some(3) => Ok(Some(Level::Balanced)),
    Some(4) => Ok(Some(Level::Strong)),
    Some(5) => Ok(Some(Level::Best)),
    Some(_) => Err(Error::Protocol),
  }
}

/// Client setup payload dispatched over any [`ControlChannel`] (e.g. `mpath-ssh`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncSetupReq {
  pub mode: SyncMode,
  pub remote_path: String,
  pub port_cnt: u16,
  pub tcp_conn_cnt: u16,
  pub cc_mode: CongestionMode,
  pub delete: bool,
  pub dry_run: bool,
  pub conflict_policy: ConflictPolicy,
  pub tcp_only: bool,
  pub compress_disabled: bool,
  pub compression_level_u8: Option<u8>,
  pub respect_gitignore: bool,
  pub exclude_li: Vec<String>,
  pub subdir: Option<String>,
  pub secret: [u8; 32],
  pub peer_visible_ip: Option<IpAddr>,
}

impl Encode for SyncSetupReq {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    self.mode.encode(w)?;
    self.remote_path.encode(w)?;
    w.u16_be(self.port_cnt)?;
    w.u16_be(self.tcp_conn_cnt)?;
    self.cc_mode.encode(w)?;
    w.bool(self.delete)?;
    w.bool(self.dry_run)?;
    self.conflict_policy.encode(w)?;
    w.bool(self.tcp_only)?;
    w.bool(self.compress_disabled)?;
    self.compression_level_u8.encode(w)?;
    w.bool(self.respect_gitignore)?;
    encode_slice(w, &self.exclude_li, MAX_EXCLUDE_RULE_CNT)?;
    self.subdir.encode(w)?;
    w.buf(&self.secret)?;
    encode_opt_ip(self.peer_visible_ip, w)
  }
}

impl<'de> Decode<'de> for SyncSetupReq {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    let mode = SyncMode::decode(r)?;
    let remote_path = String::decode(r)?;
    let port_cnt = r.u16_be()?;
    let tcp_conn_cnt = r.u16_be()?;
    let cc_mode = CongestionMode::decode(r)?;
    let delete = r.bool()?;
    let dry_run = r.bool()?;
    let conflict_policy = ConflictPolicy::decode(r)?;
    let tcp_only = r.bool()?;
    let compress_disabled = r.bool()?;
    let compression_level_u8 = Option::<u8>::decode(r)?;
    let respect_gitignore = r.bool()?;
    let exclude_li = decode_vec_bounded(r, MAX_EXCLUDE_RULE_CNT)?;
    let subdir = Option::<String>::decode(r)?;
    let secret = r.array()?;
    let peer_visible_ip = decode_opt_ip(r)?;
    Ok(Self {
      mode,
      remote_path,
      port_cnt,
      tcp_conn_cnt,
      cc_mode,
      delete,
      dry_run,
      conflict_policy,
      tcp_only,
      compress_disabled,
      compression_level_u8,
      respect_gitignore,
      exclude_li,
      subdir,
      secret,
      peer_visible_ip,
    })
  }
}

/// Server acknowledgement carrying pre-bound UDP/TCP fallback endpoints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncSetupAck {
  pub ok: bool,
  pub err_msg: String,
  pub udp_port_li: Vec<u16>,
  pub tcp_port: u16,
}

impl Encode for SyncSetupAck {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.bool(self.ok)?;
    self.err_msg.encode(w)?;
    encode_slice(w, &self.udp_port_li, 64)?;
    w.u16_be(self.tcp_port)
  }
}

impl<'de> Decode<'de> for SyncSetupAck {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    let ok = r.bool()?;
    let err_msg = String::decode(r)?;
    let udp_port_li = decode_vec_bounded(r, 64)?;
    let tcp_port = r.u16_be()?;
    Ok(Self {
      ok,
      err_msg,
      udp_port_li,
      tcp_port,
    })
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SyncCarrierReady {
  use_tcp: bool,
}

impl Encode for SyncCarrierReady {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.bool(self.use_tcp)
  }
}

impl<'de> Decode<'de> for SyncCarrierReady {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self { use_tcp: r.bool()? })
  }
}

fn encode_opt_ip(ip: Option<IpAddr>, w: &mut Writer<'_>) -> CodecResult<()> {
  match ip {
    None => w.u8(0),
    Some(IpAddr::V4(v4)) => {
      w.u8(4)?;
      w.buf(&v4.octets())
    }
    Some(IpAddr::V6(v6)) => {
      w.u8(6)?;
      w.buf(&v6.octets())
    }
  }
}

fn decode_opt_ip(r: &mut Reader<'_>) -> CodecResult<Option<IpAddr>> {
  match r.u8()? {
    0 => Ok(None),
    4 => {
      let octets: [u8; 4] = r.array()?;
      Ok(Some(IpAddr::V4(Ipv4Addr::from(octets))))
    }
    6 => {
      let octets: [u8; 16] = r.array()?;
      Ok(Some(IpAddr::V6(Ipv6Addr::from(octets))))
    }
    _ => Err(CodecError::Enum),
  }
}

fn discover_local_ip(remote_ip: IpAddr) -> Option<IpAddr> {
  let bind = if remote_ip.is_ipv6() {
    SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0)
  } else {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0)
  };
  let sock = StdUdpSocket::bind(bind).ok()?;
  sock.connect(SocketAddr::new(remote_ip, 9)).ok()?;
  let ip = sock.local_addr().ok()?.ip();
  (!ip.is_unspecified()).then_some(ip)
}

fn punch_session_token(secret: &[u8; 32]) -> u64 {
  let derived = derive_key(DOMAIN_PUNCH_TOKEN, secret);
  u64::from_le_bytes([
    derived[0], derived[1], derived[2], derived[3], derived[4], derived[5], derived[6], derived[7],
  ])
}

struct BootstrapPunchHost {
  inner: QioPunchHost,
  prebound: RefCell<VecDeque<QioLink>>,
}

impl BootstrapPunchHost {
  fn new(prebound_udp_li: Vec<QioUdpLink>) -> Self {
    Self {
      inner: QioPunchHost::new(),
      prebound: RefCell::new(prebound_udp_li.into_iter().map(QioLink::Udp).collect()),
    }
  }
}

impl PunchHost for BootstrapPunchHost {
  type Buf = SlabPage;
  type Link = QioLink;

  fn alloc_buf(&self) -> SlabPage {
    self.inner.alloc_buf()
  }

  fn recycle_buf(&self, buf: SlabPage) {
    self.inner.recycle_buf(buf);
  }

  async fn bind_udp(&self, local: &LinkAddr) -> PunchResult<Self::Link> {
    if let Some(link) = self.prebound.borrow_mut().pop_front() {
      return Ok(link);
    }
    self.inner.bind_udp(local).await
  }

  async fn bind_udp_pool(&self, local: &LinkAddr, cnt: usize) -> PunchResult<Vec<Self::Link>> {
    let mut out = Vec::with_capacity(cnt);
    {
      let mut q = self.prebound.borrow_mut();
      while out.len() < cnt {
        let Some(link) = q.pop_front() else {
          break;
        };
        out.push(link);
      }
    }
    if out.len() < cnt {
      let extra = self.inner.bind_udp_pool(local, cnt - out.len()).await?;
      out.extend(extra);
    }
    Ok(out)
  }

  async fn tcp_sim_open(
    &self,
    local: &LinkAddr,
    remote: &LinkAddr,
    dur: Duration,
  ) -> PunchResult<Self::Link> {
    self.inner.tcp_sim_open(local, remote, dur).await
  }

  async fn sleep(&self, dur: Duration) {
    self.inner.sleep(dur).await;
  }

  fn now(&self) -> Instant {
    self.inner.now()
  }
}

async fn run_punch_method(
  coord: &PunchCoordinator,
  peer_key: u64,
  role: GlareRole,
  method: PunchMethod,
  port_cnt: usize,
  ctx: &PunchContext<'_, BootstrapPunchHost, CtlPunchSignal<'_, impl ControlChannel>>,
) -> Result<Vec<PunchedPath<QioLink>>> {
  let out = match method {
    PunchMethod::Direct | PunchMethod::Cone => {
      let puncher = ConePuncher {
        port_cnt: port_cnt.max(1),
        ..Default::default()
      };
      coord.run_strategy(peer_key, role, ctx, &puncher).await?
    }
    PunchMethod::SymToCone => {
      let puncher = SymPuncher::sym_to_cone();
      coord.run_strategy(peer_key, role, ctx, &puncher).await?
    }
    PunchMethod::BothEasySym => {
      let puncher = SymPuncher::both_easy_sym();
      coord.run_strategy(peer_key, role, ctx, &puncher).await?
    }
    PunchMethod::TcpSimOpen => {
      let puncher = TcpPuncher::default();
      coord.run_strategy(peer_key, role, ctx, &puncher).await?
    }
    PunchMethod::RelayOnly => return Err(Error::Timeout),
  };
  Ok(out)
}

async fn recv_ctl_kind<C: ControlChannel>(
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
  let payload = encode_payload_vec(&SyncCarrierReady {
    use_tcp: local_use_tcp,
  })?;
  ctl
    .send(&ControlMsg::new(MSG_SYNC_TCP_READY, 1, payload))
    .await?;
  let peer = recv_ctl_kind(ctl, MSG_SYNC_TCP_READY, io_timeout).await?;
  let peer_ready: SyncCarrierReady = decode_payload(&peer.payload)?;
  Ok(local_use_tcp || peer_ready.use_tcp)
}

fn apply_setup_req(cfg: &mut SyncConfig, req: &SyncSetupReq) -> Result<()> {
  cfg.mode = req.mode;
  cfg.cc_mode = req.cc_mode;
  cfg.delete = req.delete;
  cfg.dry_run = req.dry_run;
  cfg.conflict_policy = req.conflict_policy;
  cfg.compress_disabled = req.compress_disabled;
  cfg.compression_level = u8_to_level(req.compression_level_u8)?;
  cfg.respect_gitignore = req.respect_gitignore;
  cfg.ignore_rule_li = req.exclude_li.clone();
  cfg.subdir = match req.subdir.as_deref() {
    Some(sub) => Some(WillowPath::parse(sub)?),
    None => None,
  };
  Ok(())
}

fn expand_tilde(raw: &str) -> Result<PathBuf> {
  if raw == "~" || raw.starts_with("~/") {
    let home = env::var_os("HOME")
      .map(PathBuf::from)
      .filter(|p| !p.as_os_str().is_empty())
      .ok_or(Error::PathEscape)?;
    return if raw == "~" {
      Ok(home)
    } else {
      Ok(home.join(&raw[2..]))
    };
  }
  Ok(PathBuf::from(raw))
}

fn normalize_lexical(path: &FsPath) -> Result<PathBuf> {
  let mut out = PathBuf::new();
  for comp in path.components() {
    match comp {
      Component::Prefix(_) | Component::ParentDir => return Err(Error::PathEscape),
      Component::RootDir => out.push(comp.as_os_str()),
      Component::CurDir => {}
      Component::Normal(seg) => out.push(seg),
    }
  }
  Ok(out)
}

fn canonicalize_deepest_ancestor(path: &FsPath) -> Option<PathBuf> {
  let mut cur = Some(path);
  while let Some(p) = cur {
    if p.exists() {
      return fs::canonicalize(p).ok();
    }
    cur = p.parent();
  }
  None
}

/// Resolves the server sync root from `--dir` (`base_root`, empty when unconfined)
/// and client-requested `remote_path`, enforcing strict `--dir` containment.
pub fn resolve_server_root(base_root: &FsPath, requested: &str) -> Result<PathBuf> {
  if requested.contains('\0') {
    return Err(Error::PathComponent);
  }
  if base_root.as_os_str().is_empty() {
    if requested.is_empty() || requested == "." {
      return Ok(PathBuf::from("."));
    }
    return expand_tilde(requested);
  }

  if requested.is_empty() || requested == "." {
    return Ok(base_root.to_path_buf());
  }

  let expanded = expand_tilde(requested)?;
  if expanded
    .components()
    .any(|c| matches!(c, Component::ParentDir | Component::Prefix(_)))
  {
    return Err(Error::PathEscape);
  }

  let canon_base = fs::canonicalize(base_root).ok();
  let candidate = if expanded.is_absolute() {
    let norm_base = normalize_lexical(base_root)?;
    let norm_req = normalize_lexical(&expanded)?;
    if norm_req.starts_with(&norm_base) {
      norm_req
    } else if let Some(ref cbase) = canon_base
      && norm_req.starts_with(cbase)
    {
      norm_req
    } else {
      return Err(Error::PathEscape);
    }
  } else {
    let mut out = base_root.to_path_buf();
    for comp in expanded.components() {
      if let Component::Normal(seg) = comp {
        out.push(seg);
      }
    }
    out
  };

  let mut cur: Option<&FsPath> = Some(&candidate);
  while let Some(p) = cur {
    if p == base_root || canon_base.as_deref() == Some(p) {
      break;
    }
    if let Ok(meta) = fs::symlink_metadata(p)
      && meta.file_type().is_symlink()
    {
      return Err(Error::PathEscape);
    }
    cur = p.parent();
  }
  if let Some(ref cbase) = canon_base {
    let Some(canon_anc) = canonicalize_deepest_ancestor(&candidate) else {
      return Err(Error::PathEscape);
    };
    if !canon_anc.starts_with(cbase) {
      return Err(Error::PathEscape);
    }
  }
  Ok(candidate)
}

/// Coordinates control-plane setup, automatic NAT hole punching (with multipath
/// TCP fallback), and client sync execution over any [`ControlChannel`].
pub async fn bootstrap_client_over_ctl<C: ControlChannel>(
  ctl: &C,
  peer_ip: Option<IpAddr>,
  mut cfg: SyncConfig,
  req: SyncSetupReq,
) -> Result<SyncStats> {
  let setup_bytes = encode_payload_vec(&req)?;
  ctl
    .send(&ControlMsg::new(MSG_SYNC_SETUP, 1, setup_bytes))
    .await?;

  let ack_msg = recv_ctl_kind(ctl, MSG_SYNC_SETUP_ACK, cfg.io_timeout).await?;
  let ack: SyncSetupAck = decode_payload(&ack_msg.payload)?;
  if !ack.ok {
    return Err(Error::Permission(ack.err_msg));
  }

  let port_cnt = usize::from(req.port_cnt).clamp(1, MAX_UDP_PORT_CNT);
  let tcp_cnt = usize::from(req.tcp_conn_cnt).clamp(1, MAX_TCP_CONN_CNT);
  let mut path_li: Option<Vec<PunchedPath<QioLink>>> = None;

  if !req.tcp_only {
    let bind_sa: SocketAddr = match peer_ip {
      Some(ip) if ip.is_loopback() => SocketAddr::new(ip, 0),
      Some(IpAddr::V6(_)) => SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0),
      _ => SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0),
    };
    let udp_li = QioUdpLink::bind_pool(bind_sa, port_cnt)?;
    let local_ip_hint = peer_ip.and_then(discover_local_ip);
    let mut local_cand_li = Vec::with_capacity(udp_li.len());
    for link in &udp_li {
      if let Ok(mut sa) = link.local().to_socket_addr()
        && sa.port() != 0
      {
        if sa.ip().is_unspecified()
          && let Some(lip) = local_ip_hint
        {
          sa.set_ip(lip);
        }
        local_cand_li.push(Candidate {
          addr: LinkAddr::from_socket_addr(sa),
          priority: 100,
          reflexive: false,
        });
      }
    }
    let mut remote_cand_li = Vec::new();
    if let Some(rip) = peer_ip {
      for &port in &ack.udp_port_li {
        if port != 0 {
          remote_cand_li.push(Candidate {
            addr: LinkAddr::from_socket_addr(SocketAddr::new(rip, port)),
            priority: 100,
            reflexive: true,
          });
        }
      }
    }

    let local_prof = PunchProfile::new(NatType::FullCone, 0, CLIENT_GLARE_NONCE, local_cand_li);
    let hint_remote = PunchProfile::new(NatType::FullCone, 0, SERVER_GLARE_NONCE, remote_cand_li);
    let signal = CtlPunchSignal::new(ctl);
    let host = BootstrapPunchHost::new(udp_li);
    let coord = PunchCoordinator::new();
    let peer_key = hash64(ctl.remote_endpoint().addr.as_slice());

    let punch_res = async {
      let (mut remote_prof, method, role) =
        PunchCoordinator::negotiate(&signal, &local_prof, 1).await?;
      remote_prof.candidate_li.retain(|c| c.addr.port_hint != 0);
      for c in hint_remote.candidate_li {
        if !remote_prof
          .candidate_li
          .iter()
          .any(|old| old.addr == c.addr)
        {
          remote_prof.candidate_li.push(c);
        }
      }
      let pctx = PunchContext::new(
        &host,
        &signal,
        punch_session_token(&req.secret),
        &local_prof,
        &remote_prof,
        DEFAULT_PUNCH_TIMEOUT,
      );
      run_punch_method(&coord, peer_key, role, method, port_cnt, &pctx).await
    }
    .await;

    let use_tcp = exchange_carrier_ready(ctl, punch_res.is_err(), cfg.io_timeout).await?;
    if !use_tcp && let Ok(paths) = punch_res {
      path_li = Some(paths);
    }
  }

  let final_path_li = match path_li {
    Some(paths) => paths,
    None => {
      let Some(rip) = peer_ip else {
        return Err(Error::Protocol);
      };
      if ack.tcp_port == 0 {
        return Err(Error::Timeout);
      }
      let remote_sa = SocketAddr::new(rip, ack.tcp_port);
      let remote_addr = LinkAddr::from_tcp_addr(remote_sa);
      let expected_tok = derive_key(DOMAIN_TCP_AUTH, &req.secret);
      struct TcpDialState {
        done_cnt: usize,
        path_li: Vec<PunchedPath<QioLink>>,
        err: Option<Error>,
      }

      let deadline = Instant::now() + cfg.io_timeout;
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
              timeout(rem, TcpStream::connect(current_net_core(), remote_sa)),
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
      out
    }
  };

  apply_setup_req(&mut cfg, &req)?;

  let conn = QioMpConn::from_punched(Role::Client, final_path_li, cfg.mp.clone())?;
  let auth = StandaloneSecretAuth::from_raw_secret(req.secret, b"msync-client");
  run_client_conn(conn, cfg, auth).await
}

/// Coordinates server-side setup, NAT hole punching (with TCP listener fallback),
/// and `serve_conn` execution over any [`ControlChannel`] (e.g. `StdioControlChannel`).
pub async fn bootstrap_server_over_ctl<C: ControlChannel>(
  ctl: &C,
  mut base_cfg: SyncConfig,
) -> Result<SyncStats> {
  let req_msg = recv_ctl_kind(ctl, MSG_SYNC_SETUP, base_cfg.io_timeout).await?;
  let req: SyncSetupReq = decode_payload(&req_msg.payload)?;

  let send_err_ack = |err_msg: String| {
    let ack = SyncSetupAck {
      ok: false,
      err_msg,
      udp_port_li: Vec::new(),
      tcp_port: 0,
    };
    async move {
      if let Ok(bytes) = encode_payload_vec(&ack) {
        let _ = ctl
          .send(&ControlMsg::new(MSG_SYNC_SETUP_ACK, req_msg.req_id, bytes))
          .await;
      }
    }
  };

  match resolve_server_root(&base_cfg.root, &req.remote_path) {
    Ok(resolved) => base_cfg.root = resolved,
    Err(err) => {
      send_err_ack(err.to_string()).await;
      return Err(err);
    }
  }
  if let Err(err) = apply_setup_req(&mut base_cfg, &req) {
    send_err_ack(err.to_string()).await;
    return Err(err);
  }
  if !req.dry_run
    && !base_cfg.root.exists()
    && let Err(err) = fs::create_dir_all(&base_cfg.root)
  {
    send_err_ack(err.to_string()).await;
    return Err(err.into());
  }
  base_cfg.port_cnt = usize::from(req.port_cnt).clamp(1, MAX_UDP_PORT_CNT);
  base_cfg.tcp_conn_cnt = usize::from(req.tcp_conn_cnt).clamp(1, MAX_TCP_CONN_CNT);

  let bind_sa: SocketAddr = match req.peer_visible_ip {
    Some(ip) if ip.is_loopback() => SocketAddr::new(ip, 0),
    Some(IpAddr::V6(_)) => SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0),
    _ => SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0),
  };

  let udp_li = if req.tcp_only {
    Vec::new()
  } else {
    QioUdpLink::bind_pool(bind_sa, base_cfg.port_cnt)?
  };
  let udp_port_li: Vec<u16> = udp_li
    .iter()
    .filter_map(|l| {
      l.local()
        .to_socket_addr()
        .ok()
        .map(|sa| sa.port())
        .filter(|&p| p != 0)
    })
    .collect();
  let tcp_listener = TcpListener::bind(current_net_core(), bind_sa)?;
  let tcp_port = tcp_listener.local_addr()?.port();

  let ack = SyncSetupAck {
    ok: true,
    err_msg: String::new(),
    udp_port_li: udp_port_li.clone(),
    tcp_port,
  };
  let ack_bytes = encode_payload_vec(&ack)?;
  ctl
    .send(&ControlMsg::new(
      MSG_SYNC_SETUP_ACK,
      req_msg.req_id,
      ack_bytes,
    ))
    .await?;

  let mut path_li: Option<Vec<PunchedPath<QioLink>>> = None;

  if !req.tcp_only {
    let mut local_cand_li = Vec::new();
    if let Some(vis_ip) = req.peer_visible_ip {
      for &port in &udp_port_li {
        local_cand_li.push(Candidate {
          addr: LinkAddr::from_socket_addr(SocketAddr::new(vis_ip, port)),
          priority: 100,
          reflexive: true,
        });
      }
    }

    let local_prof = PunchProfile::new(NatType::FullCone, 0, SERVER_GLARE_NONCE, local_cand_li);
    let signal = CtlPunchSignal::new(ctl);
    let host = BootstrapPunchHost::new(udp_li);
    let coord = PunchCoordinator::new();
    let peer_key = hash64(ctl.remote_endpoint().addr.as_slice());

    let punch_res = async {
      let (remote_prof, method, role) =
        PunchCoordinator::negotiate(&signal, &local_prof, 1).await?;
      let pctx = PunchContext::new(
        &host,
        &signal,
        punch_session_token(&req.secret),
        &local_prof,
        &remote_prof,
        DEFAULT_PUNCH_TIMEOUT,
      );
      run_punch_method(&coord, peer_key, role, method, base_cfg.port_cnt, &pctx).await
    }
    .await;

    let use_tcp = exchange_carrier_ready(ctl, punch_res.is_err(), base_cfg.io_timeout).await?;
    if !use_tcp && let Ok(paths) = punch_res {
      path_li = Some(paths);
    }
  }

  let final_path_li = match path_li {
    Some(paths) => paths,
    None => {
      let expected_tok = derive_key(DOMAIN_TCP_AUTH, &req.secret);
      let tcp_cnt = base_cfg.tcp_conn_cnt.clamp(1, MAX_TCP_CONN_CNT);
      let deadline = Instant::now() + base_cfg.io_timeout;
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
      out
    }
  };

  let conn = QioMpConn::from_punched(Role::Server, final_path_li, base_cfg.mp.clone())?;
  let auth = StandaloneSecretAuth::from_raw_secret(req.secret, b"msync-server");
  serve_conn(conn, base_cfg, auth).await
}
