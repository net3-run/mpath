use std::{
  env, fs,
  net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
  path::{Component, Path as FsPath, PathBuf},
};

use autozstd::Level;
use mpath_boot::{
  CLIENT_GLARE_NONCE, MSG_TCP_PUNCH_REQ, SERVER_GLARE_NONCE, accept_server_tcp,
  bind_multi_lane_udp_pool, client_tcp_punch, dial_server_tcp, inject_hint_into_profile,
  local_port_li, prepare_dual_stack_punch, recv_ctl_kind, run_dual_udp_negotiation,
  server_tcp_punch,
};
use mpath_cc::CongestionMode;
use mpath_codec::{
  Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer, decode_vec_bounded,
  encode_slice,
};
use mpath_core::Role;
use mpath_ctl::{ControlChannel, ControlMsg, decode_payload, encode_payload_vec};
use mpath_pubip::is_public_ip;
use mpath_punch::{Either, select2};
use mpath_qio::QioMpConn;
use qio::{net::current_net_core, tcp::TcpListener};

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
/// Client asks the server to enter synchronized TCP simultaneous open.
pub const MSG_SYNC_TCP_PUNCH_REQ: u16 = MSG_TCP_PUNCH_REQ;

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
  let tok = punch_session_token(&req.secret);
  let (path_li, punch_race) = if req.tcp_only {
    (None, None)
  } else {
    let hint_ip = peer_ip.or(req.peer_visible_ip);
    let pool = bind_multi_lane_udp_pool(false, port_cnt, hint_ip)?;
    let prep = prepare_dual_stack_punch(pool, CLIENT_GLARE_NONCE, hint_ip).await;
    run_dual_udp_negotiation(
      ctl,
      prep,
      peer_ip.map(|ip| (ip, ack.udp_port_li.as_slice())),
      tok,
      cfg.io_timeout,
    )
    .await?
  };

  let final_path_li = match path_li {
    Some(found) => found,
    None => {
      let Some(rip) = peer_ip else {
        return Err(Error::Protocol);
      };
      if ack.tcp_port == 0 {
        return Err(Error::Timeout);
      }
      let expected_tok = derive_key(DOMAIN_TCP_AUTH, &req.secret);
      match dial_server_tcp(
        SocketAddr::new(rip, ack.tcp_port),
        tcp_cnt,
        cfg.io_timeout,
        expected_tok,
      )
      .await
      {
        Ok(found) => found,
        Err(_) => client_tcp_punch(ctl, rip, ack.tcp_port, tok, cfg.io_timeout).await?,
      }
    }
  };

  apply_setup_req(&mut cfg, &req)?;

  let conn = QioMpConn::from_punched(Role::Client, final_path_li, cfg.mp.clone())?;
  let _punch_race_guard = punch_race;
  if let Some(ref race) = _punch_race_guard {
    race.attach_conn(&conn);
  }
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

  let pool = bind_multi_lane_udp_pool(req.tcp_only, base_cfg.port_cnt, req.peer_visible_ip)?;
  let udp_port_li: Vec<u16> = match req.peer_visible_ip {
    Some(IpAddr::V6(_)) if !pool.pub_v6_li.is_empty() => local_port_li(&pool.pub_v6_li),
    _ if !pool.pub_v4_li.is_empty() => local_port_li(&pool.pub_v4_li),
    _ => local_port_li(&pool.pub_v6_li),
  };
  let tcp_listener = TcpListener::bind(current_net_core(), bind_sa)?;
  let tcp_port = tcp_listener.local_addr()?.port();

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
  let (path_li, punch_race) = if req.tcp_only {
    (None, None)
  } else {
    let mut prep = prepare_dual_stack_punch(pool, SERVER_GLARE_NONCE, req.peer_visible_ip).await;
    if let Some(vis_ip) = req.peer_visible_ip {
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
    run_dual_udp_negotiation(ctl, prep, None, tok, base_cfg.io_timeout).await?
  };

  let final_path_li = match path_li {
    Some(found) => found,
    None => {
      let expected_tok = derive_key(DOMAIN_TCP_AUTH, &req.secret);
      let tcp_cnt = base_cfg.tcp_conn_cnt.clamp(1, MAX_TCP_CONN_CNT);
      let direct_fut = accept_server_tcp(tcp_listener, tcp_cnt, base_cfg.io_timeout, expected_tok);
      let req_fut = recv_ctl_kind(ctl, MSG_SYNC_TCP_PUNCH_REQ, base_cfg.io_timeout);
      match select2(direct_fut, req_fut).await {
        Either::Left(res) => res?,
        Either::Right(req_res) => {
          req_res?;
          let peer_ip = req
            .peer_visible_ip
            .unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
          server_tcp_punch(ctl, peer_ip, tok, base_cfg.io_timeout).await?
        }
      }
    }
  };

  let conn = QioMpConn::from_punched(Role::Server, final_path_li, base_cfg.mp.clone())?;
  if let Some(race) = punch_race {
    race.attach_conn(&conn);
  }
  let auth = StandaloneSecretAuth::from_raw_secret(req.secret, b"msync-server");
  serve_conn(conn, base_cfg, auth).await
}

#[cfg(test)]
mod tests {
  use std::net::Ipv4Addr;

  use mpath_boot::{
    OVERLAY_INITIAL_MTU, bind_pool_best_effort, build_private_v4_profile_ports,
    build_private_v6_profile_ports,
  };
  use mpath_link::{AsyncLink, LinkAddr};
  use qio::Runtime;

  use super::*;

  #[test]
  fn private_profiles_and_loopback_fast_path_stay_separate() -> Result<()> {
    Runtime::new()?.block_on(async {
      let lo: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
      let lo_pool = bind_multi_lane_udp_pool(false, 1, Some(lo))?;
      let lo_prep = prepare_dual_stack_punch(lo_pool, 7, Some(lo)).await;
      assert!(lo_prep.local_prof.v4.is_some());
      assert!(lo_prep.local_prof.v6.is_none());
      assert!(lo_prep.local_prof.private_v4.is_none());
      assert!(lo_prep.local_prof.private_v6.is_none());

      let v4_li = bind_pool_best_effort(IpAddr::V4(Ipv4Addr::LOCALHOST), 1, OVERLAY_INITIAL_MTU);
      assert_eq!(v4_li[0].meta().mtu, OVERLAY_INITIAL_MTU);
      let ov4 = Ipv4Addr::new(100, 64, 10, 2);
      let lan4 = Ipv4Addr::new(192, 168, 1, 50);
      let pub4_hint = IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8));
      let p4 =
        build_private_v4_profile_ports(&local_port_li(&v4_li), &[ov4], &[lan4], Some(pub4_hint), 9)
          .ok_or(Error::Protocol)?;
      assert_eq!(p4.candidate_li.len(), 2);
      let port = v4_li[0]
        .local()
        .to_socket_addr()
        .map_err(|_| Error::Protocol)?
        .port();
      assert_eq!(
        p4.candidate_li[0].addr,
        LinkAddr::from_socket_addr(SocketAddr::new(IpAddr::V4(ov4), port))
      );
      assert_eq!(
        p4.candidate_li[1].addr,
        LinkAddr::from_socket_addr(SocketAddr::new(IpAddr::V4(lan4), port))
      );

      let v6_li = bind_pool_best_effort(IpAddr::V6(Ipv6Addr::LOCALHOST), 1, OVERLAY_INITIAL_MTU);
      if let Some(link6) = v6_li.first() {
        assert_eq!(link6.meta().mtu, OVERLAY_INITIAL_MTU);
        let ov6 = Ipv6Addr::new(0xfd7a, 0x115c, 0xa1e0, 0, 0, 0, 0, 1);
        let p6 = build_private_v6_profile_ports(&local_port_li(&v6_li), &[ov6], None, 11)
          .ok_or(Error::Protocol)?;
        assert_eq!(p6.candidate_li.len(), 1);
      }
      Ok(())
    })
  }
}
