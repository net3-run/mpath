use std::{
  cell::RefCell,
  collections::VecDeque,
  env, fs, mem,
  net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket as StdUdpSocket},
  path::{Component, Path as FsPath, PathBuf},
  rc::Rc,
  time::{Duration, Instant},
};

use autozstd::Level;
use blake3::Hash as Blake3Hash;
use mpath_cc::CongestionMode;
use mpath_codec::{
  Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer, decode_vec_bounded,
  encode_slice,
};
use mpath_core::Role;
use mpath_ctl::{ControlChannel, ControlMsg, decode_payload, encode_payload_vec};
use mpath_link::{LinkAddr, LinkId};
use mpath_nat::NatType;
use mpath_pubip::{
  BUILTIN_STUN_V4_LI, BUILTIN_STUN_V6_LI, HedgedCfg, PubIpCfg, PubIpService, PubIpSnapshot,
  current as current_pubip, is_public_ip, is_public_ipv4, is_public_ipv6, reflect_tcp_socket,
  reflect_udp_socket, scan_local_iface_li,
};
use mpath_punch::{
  BOTH_EASY_SYM_SOCKET_CNT, Candidate, CtlPunchSignal, DualStackProfile, Either, NoopSignal,
  PunchContext, PunchMethod, PunchProfile, PunchStrategy, PunchedPath, SPRAY_PORT_CNT,
  SYM_SOCKET_CNT, TcpPuncher, UdpProbeCfg, build_family_dst_li, exchange_dual_profile,
  probe_udp_links, select_punch_method, select2,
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
/// Client asks the server to enter synchronized TCP simultaneous open.
pub const MSG_SYNC_TCP_PUNCH_REQ: u16 = 0x8103;

const DEFAULT_PUNCH_TIMEOUT: Duration = Duration::from_millis(2500);
const TCP_STUN_WAIT: Duration = Duration::from_millis(1200);
const TCP_PUNCH_TIMEOUT: Duration = Duration::from_secs(6);
const TCP_DIRECT_CONNECT_MAX: Duration = Duration::from_secs(3);
const OVERLAY_INITIAL_MTU: u16 = 1200;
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

fn push_cand(li: &mut Vec<Candidate>, addr: LinkAddr, priority: u32, reflexive: bool) {
  if addr.port_hint == 0 {
    return;
  }
  if let Some(old) = li.iter_mut().find(|c| c.addr == addr) {
    if priority > old.priority {
      old.priority = priority;
      old.reflexive = reflexive;
    }
    return;
  }
  li.push(Candidate {
    addr,
    priority,
    reflexive,
  });
}

fn local_port_li(link_li: &[QioUdpLink]) -> Vec<u16> {
  link_li
    .iter()
    .filter_map(|l| {
      l.local()
        .to_socket_addr()
        .ok()
        .map(|sa| sa.port())
        .filter(|&p| p != 0)
    })
    .collect()
}

struct BoundUdpPool {
  pub_v4_li: Vec<QioUdpLink>,
  pub_v6_li: Vec<QioUdpLink>,
  priv_v4_li: Vec<QioUdpLink>,
  priv_v6_li: Vec<QioUdpLink>,
}

fn push_ip_ports(
  cand_li: &mut Vec<Candidate>,
  ip: IpAddr,
  port_li: &[u16],
  priority: u32,
  reflexive: bool,
) {
  for &port in port_li {
    push_cand(
      cand_li,
      LinkAddr::from_socket_addr(SocketAddr::new(ip, port)),
      priority,
      reflexive,
    );
  }
}

fn inject_hint_into_profile(
  prof: &mut Option<PunchProfile>,
  ip: IpAddr,
  port_li: &[u16],
  nonce: u64,
  priority: u32,
  reflexive: bool,
) {
  if port_li.is_empty() {
    return;
  }
  let target =
    prof.get_or_insert_with(|| PunchProfile::new(NatType::FullCone, 0, nonce, Vec::new()));
  push_ip_ports(&mut target.candidate_li, ip, port_li, priority, reflexive);
}

fn bind_pool_best_effort(ip: IpAddr, cnt: usize, mtu_hint: u16) -> Vec<QioUdpLink> {
  if cnt == 0 {
    return Vec::new();
  }
  let li = QioUdpLink::bind_pool(SocketAddr::new(ip, 0), cnt).unwrap_or_default();
  if mtu_hint > 0 {
    li.into_iter().map(|link| link.with_mtu(mtu_hint)).collect()
  } else {
    li
  }
}

fn bind_multi_lane_udp_pool(
  tcp_only: bool,
  port_cnt: usize,
  loopback_ip: Option<IpAddr>,
) -> Result<BoundUdpPool> {
  if tcp_only {
    return Ok(BoundUdpPool {
      pub_v4_li: Vec::new(),
      pub_v6_li: Vec::new(),
      priv_v4_li: Vec::new(),
      priv_v6_li: Vec::new(),
    });
  }
  if let Some(ip) = loopback_ip.filter(|ip| ip.is_loopback()) {
    let pool = QioUdpLink::bind_pool(SocketAddr::new(ip, 0), port_cnt)?;
    return if ip.is_ipv6() {
      Ok(BoundUdpPool {
        pub_v4_li: Vec::new(),
        pub_v6_li: pool,
        priv_v4_li: Vec::new(),
        priv_v6_li: Vec::new(),
      })
    } else {
      Ok(BoundUdpPool {
        pub_v4_li: pool,
        pub_v6_li: Vec::new(),
        priv_v4_li: Vec::new(),
        priv_v6_li: Vec::new(),
      })
    };
  }
  let priv_cnt = port_cnt.min(2);
  Ok(BoundUdpPool {
    pub_v4_li: bind_pool_best_effort(IpAddr::V4(Ipv4Addr::UNSPECIFIED), port_cnt, 0),
    pub_v6_li: bind_pool_best_effort(IpAddr::V6(Ipv6Addr::UNSPECIFIED), port_cnt, 0),
    priv_v4_li: bind_pool_best_effort(
      IpAddr::V4(Ipv4Addr::UNSPECIFIED),
      priv_cnt,
      OVERLAY_INITIAL_MTU,
    ),
    priv_v6_li: bind_pool_best_effort(
      IpAddr::V6(Ipv6Addr::UNSPECIFIED),
      priv_cnt,
      OVERLAY_INITIAL_MTU,
    ),
  })
}

async fn reflect_pool_stun(
  link_li: Vec<QioUdpLink>,
  stun_li: Vec<SocketAddr>,
  wait: Duration,
) -> (Vec<QioUdpLink>, Vec<SocketAddr>) {
  let cnt = link_li.len();
  if cnt == 0 || stun_li.is_empty() {
    return (link_li, Vec::new());
  }
  let stun_rc = Rc::new(stun_li);
  let out = Rc::new(RefCell::new(Vec::with_capacity(cnt)));
  let done = Rc::new(RefCell::new(0usize));
  let notify = Rc::new(Notify::new());

  for (idx, link) in link_li.into_iter().enumerate() {
    let stun_c = Rc::clone(&stun_rc);
    let out_c = Rc::clone(&out);
    let done_c = Rc::clone(&done);
    let wake_c = Rc::clone(&notify);
    spawn_local(async move {
      let mapped = reflect_udp_socket(link.sock(), &stun_c, wait).await.ok();
      out_c.borrow_mut().push((idx, link, mapped));
      *done_c.borrow_mut() += 1;
      wake_c.notify_one();
    })
    .detach();
  }

  while *done.borrow() < cnt {
    notify.notified().await;
  }

  let mut item_li: Vec<(usize, QioUdpLink, Option<SocketAddr>)> =
    out.borrow_mut().drain(..).collect();
  item_li.sort_by_key(|(idx, ..)| *idx);
  let mut restored = Vec::with_capacity(cnt);
  let mut mapped_li = Vec::new();
  for (_, link, mapped) in item_li {
    restored.push(link);
    if let Some(sa) = mapped
      && sa.port() != 0
    {
      mapped_li.push(sa);
    }
  }
  (restored, mapped_li)
}

async fn fast_pubip_snapshot() -> PubIpSnapshot {
  if let Some(snap) = current_pubip()
    && (snap.v4.is_some() || snap.v6.is_some())
  {
    return snap;
  }
  let fast_cfg = PubIpCfg {
    probe_timeout: Duration::from_millis(1200),
    enable_mirror_cold_start: false,
    raced_cfg: HedgedCfg {
      total_timeout: Duration::from_millis(1000),
      attempt_timeout: Duration::from_millis(650),
      ..HedgedCfg::default()
    },
    ..PubIpCfg::default()
  };
  PubIpService::new(fast_cfg).probe_once().await
}

struct PreparedDualPunch {
  local_prof: DualStackProfile,
  pub_v4_li: Vec<QioUdpLink>,
  pub_v6_li: Vec<QioUdpLink>,
  priv_v4_li: Vec<QioUdpLink>,
  priv_v6_li: Vec<QioUdpLink>,
}

fn build_loopback_profile(link_li: &[QioUdpLink], nonce: u64) -> Option<PunchProfile> {
  if link_li.is_empty() {
    return None;
  }
  let mut cand_li = Vec::with_capacity(link_li.len());
  for link in link_li {
    push_cand(&mut cand_li, *link.local(), 100, false);
  }
  Some(PunchProfile::new(NatType::FullCone, 0, nonce, cand_li))
}

fn build_private_v4_profile(
  priv_v4_li: &[QioUdpLink],
  overlay_v4_li: &[Ipv4Addr],
  lan_v4_li: &[Ipv4Addr],
  hint_ip: Option<IpAddr>,
  nonce: u64,
) -> Option<PunchProfile> {
  if priv_v4_li.is_empty() {
    return None;
  }
  let port_li = local_port_li(priv_v4_li);
  if port_li.is_empty() {
    return None;
  }
  let mut cand_li = Vec::new();
  for &ip in overlay_v4_li {
    push_ip_ports(&mut cand_li, IpAddr::V4(ip), &port_li, 110, false);
  }
  for &ip in lan_v4_li {
    push_ip_ports(&mut cand_li, IpAddr::V4(ip), &port_li, 90, false);
  }
  if let Some(IpAddr::V4(h4)) = hint_ip
    && !is_public_ipv4(h4)
    && !h4.is_loopback()
  {
    push_ip_ports(&mut cand_li, IpAddr::V4(h4), &port_li, 100, false);
  }
  if cand_li.is_empty() {
    None
  } else {
    Some(PunchProfile::new(NatType::FullCone, 0, nonce, cand_li))
  }
}

fn build_private_v6_profile(
  priv_v6_li: &[QioUdpLink],
  overlay_v6_li: &[Ipv6Addr],
  hint_ip: Option<IpAddr>,
  nonce: u64,
) -> Option<PunchProfile> {
  if priv_v6_li.is_empty() {
    return None;
  }
  let port_li = local_port_li(priv_v6_li);
  if port_li.is_empty() {
    return None;
  }
  let mut cand_li = Vec::new();
  for &ip in overlay_v6_li {
    push_ip_ports(&mut cand_li, IpAddr::V6(ip), &port_li, 115, false);
  }
  if let Some(IpAddr::V6(h6)) = hint_ip
    && !is_public_ipv6(h6)
    && !h6.is_loopback()
  {
    push_ip_ports(&mut cand_li, IpAddr::V6(h6), &port_li, 100, false);
  }
  if cand_li.is_empty() {
    None
  } else {
    Some(PunchProfile::new(NatType::FullCone, 0, nonce, cand_li))
  }
}

async fn prepare_dual_stack_punch(
  pool: BoundUdpPool,
  nonce: u64,
  peer_ip_hint: Option<IpAddr>,
) -> PreparedDualPunch {
  if peer_ip_hint.is_some_and(|ip| ip.is_loopback()) {
    let local_prof = DualStackProfile {
      v4: build_loopback_profile(&pool.pub_v4_li, nonce),
      v6: build_loopback_profile(&pool.pub_v6_li, nonce),
      private_v4: None,
      private_v6: None,
    };
    return PreparedDualPunch {
      local_prof,
      pub_v4_li: pool.pub_v4_li,
      pub_v6_li: pool.pub_v6_li,
      priv_v4_li: pool.priv_v4_li,
      priv_v6_li: pool.priv_v6_li,
    };
  }

  let snap_slot = Rc::new(RefCell::new(None));
  let v4_slot = Rc::new(RefCell::new(None));
  let v6_slot = Rc::new(RefCell::new(None));
  let remaining = Rc::new(RefCell::new(3u8));
  let notify = Rc::new(Notify::new());

  {
    let slot = Rc::clone(&snap_slot);
    let rem = Rc::clone(&remaining);
    let wake = Rc::clone(&notify);
    spawn_local(async move {
      let s = fast_pubip_snapshot().await;
      *slot.borrow_mut() = Some(s);
      *rem.borrow_mut() -= 1;
      wake.notify_one();
    })
    .detach();
  }
  {
    let slot = Rc::clone(&v4_slot);
    let rem = Rc::clone(&remaining);
    let wake = Rc::clone(&notify);
    let pub_v4_li = pool.pub_v4_li;
    let stun4: Vec<SocketAddr> = BUILTIN_STUN_V4_LI.iter().map(|s| s.addr).take(4).collect();
    spawn_local(async move {
      let res = reflect_pool_stun(pub_v4_li, stun4, Duration::from_millis(450)).await;
      *slot.borrow_mut() = Some(res);
      *rem.borrow_mut() -= 1;
      wake.notify_one();
    })
    .detach();
  }
  {
    let slot = Rc::clone(&v6_slot);
    let rem = Rc::clone(&remaining);
    let wake = Rc::clone(&notify);
    let pub_v6_li = pool.pub_v6_li;
    let stun6: Vec<SocketAddr> = BUILTIN_STUN_V6_LI.iter().map(|s| s.addr).take(4).collect();
    spawn_local(async move {
      let res = reflect_pool_stun(pub_v6_li, stun6, Duration::from_millis(450)).await;
      *slot.borrow_mut() = Some(res);
      *rem.borrow_mut() -= 1;
      wake.notify_one();
    })
    .detach();
  }

  while *remaining.borrow() > 0 {
    notify.notified().await;
  }

  let snap = snap_slot.borrow_mut().take().unwrap_or_default();
  let (pub_v4_li, stun_v4_mapped) = v4_slot.borrow_mut().take().unwrap_or_default();
  let (pub_v6_li, stun_v6_mapped) = v6_slot.borrow_mut().take().unwrap_or_default();
  let local_net = scan_local_iface_li();
  let hint_ip = peer_ip_hint.and_then(discover_local_ip);

  let v4_port_li = local_port_li(&pub_v4_li);
  let v4_prof = if pub_v4_li.is_empty() {
    None
  } else {
    let mut cand_li = Vec::new();
    for sa in stun_v4_mapped {
      push_cand(&mut cand_li, LinkAddr::from_socket_addr(sa), 120, true);
    }
    if let Some(pub4) = snap.v4
      && is_public_ipv4(pub4)
    {
      push_ip_ports(&mut cand_li, IpAddr::V4(pub4), &v4_port_li, 110, true);
    }
    for &pub4 in &local_net.public_v4_li {
      push_ip_ports(&mut cand_li, IpAddr::V4(pub4), &v4_port_li, 100, false);
    }
    if let Some(IpAddr::V4(h4)) = hint_ip
      && is_public_ipv4(h4)
    {
      push_ip_ports(&mut cand_li, IpAddr::V4(h4), &v4_port_li, 60, false);
    }
    let nat = if snap.nat_v4 == NatType::Unknown {
      NatType::PortRestricted
    } else {
      snap.nat_v4
    };
    Some(PunchProfile::new(nat, snap.stride_v4, nonce, cand_li))
  };

  let v6_port_li = local_port_li(&pub_v6_li);
  let v6_prof = if pub_v6_li.is_empty() {
    None
  } else {
    let mut cand_li = Vec::new();
    for sa in stun_v6_mapped {
      push_cand(&mut cand_li, LinkAddr::from_socket_addr(sa), 130, true);
    }
    if let Some(pub6) = snap.v6
      && is_public_ipv6(pub6)
    {
      push_ip_ports(&mut cand_li, IpAddr::V6(pub6), &v6_port_li, 125, true);
    }
    for &pub6 in &local_net.public_v6_li {
      push_ip_ports(&mut cand_li, IpAddr::V6(pub6), &v6_port_li, 120, false);
    }
    if let Some(IpAddr::V6(h6)) = hint_ip
      && is_public_ipv6(h6)
    {
      push_ip_ports(&mut cand_li, IpAddr::V6(h6), &v6_port_li, 60, false);
    }
    let nat = if snap.nat_v6 == NatType::Unknown {
      if !local_net.public_v6_li.is_empty() {
        NatType::OpenInternet
      } else {
        NatType::PortRestricted
      }
    } else {
      snap.nat_v6
    };
    Some(PunchProfile::new(nat, 0, nonce, cand_li))
  };

  let priv_v4_prof = build_private_v4_profile(
    &pool.priv_v4_li,
    &local_net.overlay_v4_li,
    &local_net.lan_v4_li,
    hint_ip,
    nonce,
  );
  let priv_v6_prof =
    build_private_v6_profile(&pool.priv_v6_li, &local_net.overlay_v6_li, hint_ip, nonce);

  PreparedDualPunch {
    local_prof: DualStackProfile {
      v4: v4_prof,
      v6: v6_prof,
      private_v4: priv_v4_prof,
      private_v6: priv_v6_prof,
    },
    pub_v4_li,
    pub_v6_li,
    priv_v4_li: pool.priv_v4_li,
    priv_v6_li: pool.priv_v6_li,
  }
}

struct DualPunchState {
  ready_li: Vec<PunchedPath<QioLink>>,
  pending_cnt: u8,
  adder: Option<QioMpPathAdder<QioLink>>,
}

struct DualPunchRace {
  state: Rc<RefCell<DualPunchState>>,
  stop: Rc<AbortSource>,
}

impl Drop for DualPunchRace {
  fn drop(&mut self) {
    self.stop.abort();
  }
}

impl DualPunchRace {
  fn attach_conn(&self, conn: &QioMpConn<QioLink>) {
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

  fn abort(&self) {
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

async fn race_dual_stack_udp(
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

async fn run_dual_udp_negotiation<C: ControlChannel>(
  ctl: &C,
  prep: PreparedDualPunch,
  client_hint: Option<(IpAddr, &[u16])>,
  secret: &[u8; 32],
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

  let (found, race) = race_dual_stack_udp(prep, remote_prof, punch_session_token(secret)).await;
  let use_tcp = exchange_carrier_ready(ctl, found.is_none(), io_timeout).await?;
  if !use_tcp && let Some(initial) = found {
    Ok((Some(initial), Some(race)))
  } else {
    race.abort();
    Ok((None, None))
  }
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

/// Builds local/reflexive TCP candidates for synchronized simultaneous open.
///
/// The reflected public mapping is best-effort: when STUN/TCP is unreachable a
/// reusable local port is reserved so the outgoing retry loop still has a bind.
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
      // Public-IP hosts report identical local/mapped endpoints; keep the
      // candidate non-reflexive so it remains the simultaneous-open bind.
      push_cand(&mut cand_li, LinkAddr::from_tcp_addr(actual), 120, false);
    }
    Ok((actual, mapped)) => {
      // Advertise the reachable mapping first; `pick_local_bind` still finds
      // the non-reflexive local candidate for the outgoing connect.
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
async fn client_tcp_punch<C: ControlChannel>(
  ctl: &C,
  peer_ip: IpAddr,
  peer_tcp_port: u16,
  secret: &[u8; 32],
  io_timeout: Duration,
) -> Result<Vec<PunchedPath<QioLink>>> {
  ctl
    .send(&ControlMsg::new(MSG_SYNC_TCP_PUNCH_REQ, 1, Vec::new()))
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
    punch_session_token(secret),
    &local_prof,
    &remote_prof,
    TCP_PUNCH_TIMEOUT.min(io_timeout),
  );
  Ok(TcpPuncher::default().initiate(&pctx).await?)
}

/// Server-side synchronized TCP simultaneous open answering `MSG_SYNC_TCP_PUNCH_REQ`.
async fn server_tcp_punch<C: ControlChannel>(
  ctl: &C,
  peer_ip: IpAddr,
  secret: &[u8; 32],
  io_timeout: Duration,
) -> Result<Vec<PunchedPath<QioLink>>> {
  let local_prof = build_tcp_punch_profile(peer_ip, SERVER_GLARE_NONCE).await;
  let remote_prof = PunchProfile::new(NatType::FullCone, 0, CLIENT_GLARE_NONCE, Vec::new());
  let host = QioPunchHost::new();
  let signal = CtlPunchSignal::new(ctl);
  let pctx = PunchContext::new(
    &host,
    &signal,
    punch_session_token(secret),
    &local_prof,
    &remote_prof,
    TCP_PUNCH_TIMEOUT.min(io_timeout),
  );
  Ok(TcpPuncher::default().respond(&pctx).await?)
}

/// Dials the server's advertised TCP listener with an authenticated token.
async fn dial_server_tcp(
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
async fn accept_server_tcp(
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
      &req.secret,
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
        Err(_) => client_tcp_punch(ctl, rip, ack.tcp_port, &req.secret, cfg.io_timeout).await?,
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
    run_dual_udp_negotiation(ctl, prep, None, &req.secret, base_cfg.io_timeout).await?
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
          server_tcp_punch(ctl, peer_ip, &req.secret, base_cfg.io_timeout).await?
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

  use mpath_link::AsyncLink;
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
      let p4 = build_private_v4_profile(&v4_li, &[ov4], &[lan4], Some(pub4_hint), 9)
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
        let p6 = build_private_v6_profile(&v6_li, &[ov6], None, 11).ok_or(Error::Protocol)?;
        assert_eq!(p6.candidate_li.len(), 1);
      }
      Ok(())
    })
  }
}
