use std::{
  env,
  fmt::{Debug, Formatter, Result as FmtResult},
  fs,
  net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
  path::{Component, Path as FsPath, PathBuf},
  time::Duration,
};

use autozstd::Level;
use mpath_boot::{
  BootCfg, CLIENT_GLARE_NONCE, PeerBootSpec, bind_multi_lane_udp_pool, boot_client_p2p,
  boot_server_p2p, local_port_li, prepare_dual_stack_punch, recv_ctl_kind,
};
use mpath_cc::CongestionMode;
use mpath_codec::{
  Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer, decode_vec_bounded,
  encode_slice,
};
use mpath_ctl::{ControlChannel, ControlMsg, decode_payload, encode_payload_vec};
use qio::{net::current_net_core, spawn_local, tcp::TcpListener};

use crate::{
  Error, Result,
  auth::StandaloneSecretAuth,
  engine::{
    MAX_TCP_CONN_CNT, MAX_UDP_PORT_CNT, SyncConfig, SyncStats, run_client_conn, serve_conn,
  },
  model::{Path as WillowPath, derive_key},
  proto::{ConflictPolicy, SyncMode},
  security::{SessionKey, wipe},
};

/// Control message announcing sync session parameters over `mpath_ctl`.
pub const MSG_SYNC_SETUP: u16 = 0x8100;
/// Control message confirming bound UDP/TCP ports from the server side.
pub const MSG_SYNC_SETUP_ACK: u16 = 0x8101;

const MAX_EXCLUDE_RULE_CNT: usize = 1024;
const DOMAIN_PUNCH_TOKEN: &str = "mpath/sync-punch-token/v1";
const DOMAIN_TCP_AUTH: &str = "mpath/sync-tcp-auth/v1";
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
    Some(Level::UltraFast) => Some(6),
    Some(Level::SuperFast) => Some(7),
    Some(Level::High) => Some(8),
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
    Some(6) => Ok(Some(Level::UltraFast)),
    Some(7) => Ok(Some(Level::SuperFast)),
    Some(8) => Ok(Some(Level::High)),
    Some(_) => Err(Error::Protocol),
  }
}

/// Client setup payload dispatched over any [`ControlChannel`] (e.g. `mpath-ssh`).
#[derive(Clone, PartialEq, Eq)]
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

impl Debug for SyncSetupReq {
  fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
    f.debug_struct("SyncSetupReq")
      .field("mode", &self.mode)
      .field("remote_path", &self.remote_path)
      .field("port_cnt", &self.port_cnt)
      .field("tcp_conn_cnt", &self.tcp_conn_cnt)
      .field("cc_mode", &self.cc_mode)
      .field("delete", &self.delete)
      .field("dry_run", &self.dry_run)
      .field("conflict_policy", &self.conflict_policy)
      .field("tcp_only", &self.tcp_only)
      .field("compress_disabled", &self.compress_disabled)
      .field("compression_level_u8", &self.compression_level_u8)
      .field("respect_gitignore", &self.respect_gitignore)
      .field("exclude_li", &self.exclude_li)
      .field("subdir", &self.subdir)
      .field("secret", &"[REDACTED]")
      .field("peer_visible_ip", &self.peer_visible_ip)
      .finish()
  }
}

impl Drop for SyncSetupReq {
  fn drop(&mut self) {
    wipe(&mut self.secret);
  }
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

fn punch_session_token(secret: &[u8; 32]) -> u64 {
  let derived = derive_key(DOMAIN_PUNCH_TOKEN, secret);
  u64::from_le_bytes([
    derived[0], derived[1], derived[2], derived[3], derived[4], derived[5], derived[6], derived[7],
  ])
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
      Component::ParentDir => return Err(Error::PathEscape),
      Component::Prefix(prefix) => out.push(prefix.as_os_str()),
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
    .any(|c| matches!(c, Component::ParentDir))
  {
    return Err(Error::PathEscape);
  }
  let has_prefix = expanded
    .components()
    .any(|c| matches!(c, Component::Prefix(_)));
  if (expanded.has_root() || has_prefix) && !expanded.is_absolute() {
    return Err(Error::PathEscape);
  }

  let canon_base = fs::canonicalize(base_root).ok();
  let candidate = if expanded.is_absolute() {
    let norm_base = normalize_lexical(base_root)?;
    let norm_req = normalize_lexical(&expanded)?;
    if norm_req.starts_with(&norm_base) {
      norm_req
    } else if let Some(ref cbase) = canon_base
      && (norm_req.starts_with(cbase)
        || canonicalize_deepest_ancestor(&norm_req).is_some_and(|anc| anc.starts_with(cbase)))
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
  let port_cnt = usize::from(req.port_cnt).clamp(1, MAX_UDP_PORT_CNT);
  let tcp_cnt = usize::from(req.tcp_conn_cnt).clamp(1, MAX_TCP_CONN_CNT);
  let tok = punch_session_token(&req.secret);
  let expected_tok = derive_key(DOMAIN_TCP_AUTH, &req.secret);
  apply_setup_req(&mut cfg, &req)?;

  let prep_task = if !req.tcp_only {
    let hint_ip = peer_ip.or(req.peer_visible_ip);
    let pool = bind_multi_lane_udp_pool(false, port_cnt, hint_ip)?;
    Some(spawn_local(async move {
      prepare_dual_stack_punch(pool, CLIENT_GLARE_NONCE, hint_ip).await
    }))
  } else {
    None
  };

  let setup_bytes = encode_payload_vec(&req)?;
  ctl
    .send(&ControlMsg::new(MSG_SYNC_SETUP, 1, setup_bytes))
    .await?;

  let ack_msg = recv_ctl_kind(ctl, MSG_SYNC_SETUP_ACK, cfg.io_timeout).await?;
  let ack: SyncSetupAck = decode_payload(&ack_msg.payload)?;
  if !ack.ok {
    return Err(Error::Permission(ack.err_msg));
  }

  let prep_opt = match prep_task {
    Some(task) => Some(task.await?),
    None => None,
  };
  let boot_cfg = BootCfg {
    port_cnt,
    tcp_conn_cnt: tcp_cnt,
    tcp_only: req.tcp_only,
    io_timeout: cfg.io_timeout,
    udp_punch_timeout: Duration::from_millis(2500),
    mp_cfg: cfg.mp.clone(),
  };
  let peer = PeerBootSpec {
    peer_ip,
    peer_udp_port_li: ack.udp_port_li,
    peer_tcp_port: ack.tcp_port,
    session_token: tok,
    tcp_auth_tok: expected_tok,
  };
  let session_key = SessionKey::derive(&req.secret);
  let boot = boot_client_p2p(
    ctl,
    session_key.aead_carrier(true),
    prep_opt,
    &peer,
    &boot_cfg,
  )
  .await?;
  let auth = StandaloneSecretAuth::from_raw_secret(req.secret, b"msync-client");
  let (conn, _race_guard, _) = boot.into_parts();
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

  let pool = match bind_multi_lane_udp_pool(req.tcp_only, base_cfg.port_cnt, req.peer_visible_ip) {
    Ok(p) => p,
    Err(err) => {
      send_err_ack(err.to_string()).await;
      return Err(err.into());
    }
  };
  let udp_port_li: Vec<u16> = match req.peer_visible_ip {
    Some(IpAddr::V6(_)) if !pool.pub_v6_li.is_empty() => local_port_li(&pool.pub_v6_li),
    _ if !pool.pub_v4_li.is_empty() => local_port_li(&pool.pub_v4_li),
    _ => local_port_li(&pool.pub_v6_li),
  };
  let tcp_listener = match TcpListener::bind(current_net_core(), bind_sa) {
    Ok(l) => l,
    Err(err) => {
      send_err_ack(err.to_string()).await;
      return Err(err.into());
    }
  };
  let tcp_port = match tcp_listener.local_addr() {
    Ok(sa) => sa.port(),
    Err(err) => {
      send_err_ack(err.to_string()).await;
      return Err(err.into());
    }
  };

  let ack = SyncSetupAck {
    ok: true,
    err_msg: String::new(),
    udp_port_li,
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

  let tok = punch_session_token(&req.secret);
  let expected_tok = derive_key(DOMAIN_TCP_AUTH, &req.secret);
  let tcp_cnt = base_cfg.tcp_conn_cnt.clamp(1, MAX_TCP_CONN_CNT);
  let boot_cfg = BootCfg {
    port_cnt: base_cfg.port_cnt,
    tcp_conn_cnt: tcp_cnt,
    tcp_only: req.tcp_only,
    io_timeout: base_cfg.io_timeout,
    udp_punch_timeout: Duration::from_millis(2500),
    mp_cfg: base_cfg.mp.clone(),
  };
  let peer = PeerBootSpec {
    peer_ip: req.peer_visible_ip,
    peer_udp_port_li: Vec::new(),
    peer_tcp_port: 0,
    session_token: tok,
    tcp_auth_tok: expected_tok,
  };
  let session_key = SessionKey::derive(&req.secret);
  let boot = boot_server_p2p(
    ctl,
    session_key.aead_carrier(false),
    (!req.tcp_only).then_some(pool),
    tcp_listener,
    &peer,
    &boot_cfg,
  )
  .await?;
  let auth = StandaloneSecretAuth::from_raw_secret(req.secret, b"msync-server");
  let (conn, _race_guard, _) = boot.into_parts();
  serve_conn(conn, base_cfg, auth).await
}
