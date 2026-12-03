pub(crate) mod client;
pub(crate) mod common;
mod server;
mod session;

use std::{
  net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
  path::PathBuf,
  time::Duration,
};

use autozstd::Level;
pub use client::run_client_conn;
use mpath_cc::{CongestionMode, MSS_BYTE};
use mpath_core::{MTU_HARD_MAX, MpConfig};
use mpath_hio::{HioMpConn, HioUdpLink, SlabPage};
use mpath_link::{AsyncLink, LinkAddr};
pub use session::SubscriptionSession;

use crate::{
  Result,
  auth::{SeedPolicy, SyncAuth},
  ignore::DEFAULT_IGNORE_FILE,
  model::{Path as WillowPath, PayloadDigest},
  pipeline::build_io_runtime,
  proto::{ConflictPolicy, SyncMode, SyncPathRule},
  security::{SecureLink, SessionKey},
};

/// Peak send/receive window for one sync session. A 100 ms, 1 Gbps path needs
/// about 12 MiB of BDP; 16 MiB keeps that covered while avoiding the 64 MiB
/// library ceiling that dominates RSS on loopback and LAN syncs.
const WND_MAX_SYNC: u64 = 16 * 1024 * 1024;

/// Default concurrent UDP ports (balanced for ECMP diversity, ISP policer
/// bypass, and GSO/`recvmmsg` batching per SIGCOMM '11 / '16).
pub const DEFAULT_UDP_PORT_CNT: usize = 4;
/// Upper bound on aggregated UDP ports per session.
pub const MAX_UDP_PORT_CNT: usize = 8;
/// Default parallel TCP fallback connections (Altman et al., INFOCOM '06: 3
/// flows reach ~90% link utilization without excessive window synchronization).
pub const DEFAULT_TCP_CONN_CNT: usize = 3;
/// Upper bound on parallel TCP fallback connections (INFOCOM '06: ~95% ceiling).
pub const MAX_TCP_CONN_CNT: usize = 6;
/// Default stall watchdog timeout when no incremental bytes flow.
pub const DEFAULT_STALL_TIMEOUT_SECS: u64 = 60;

/// Raises the DPLPMTUD ceiling for loopback jumbo datagrams. Enabled only on
/// the pinned production reactor, where a dedicated receive core drains the
/// larger bursts; unpinned embedding (tests, shared runtimes) keeps the
/// conservative Ethernet ceiling.
pub(crate) fn tune_loopback_mtu(mp: &mut MpConfig, jumbo: bool) {
  if jumbo {
    mp.mtu_max = mp.mtu_max.max(MTU_HARD_MAX);
  }
}

/// Raises the advertised link MTU so receive drain buffers can hold jumbo
/// probes; non-jumbo links keep their detected MTU.
pub(crate) fn tune_link_mtu(link: HioUdpLink, jumbo: bool) -> HioUdpLink {
  if jumbo {
    link.with_mtu(MTU_HARD_MAX)
  } else {
    link
  }
}

/// Server-side link tuning: the bound local address decides loopback status.
/// A wildcard bind cannot prove the peer is local, so it keeps the
/// conservative MTU; jumbo requires an explicit loopback listen address.
fn tune_server_link(link: HioUdpLink, pin_cpu: bool) -> HioUdpLink {
  let loopback = link
    .meta()
    .local
    .to_socket_addr()
    .is_ok_and(|addr| addr.ip().is_loopback());
  tune_link_mtu(link, pin_cpu && loopback)
}

/// Configuration for a `msync` server, client, or subscription session.
#[derive(Clone, Debug)]
pub struct SyncConfig {
  pub root: PathBuf,
  pub subdir: Option<WillowPath>,
  pub mode: SyncMode,
  pub conflict_policy: ConflictPolicy,
  pub respect_gitignore: bool,
  pub ignore_file: Option<PathBuf>,
  pub ignore_rule_li: Vec<String>,
  pub seed_policy: SeedPolicy,
  pub upload_limit_kbps: u64,
  pub rule_li: Vec<SyncPathRule>,
  pub pin_cpu: bool,
  pub worker_cnt: usize,
  pub port_cnt: usize,
  pub tcp_conn_cnt: usize,
  pub mp: MpConfig,
  pub cc_mode: CongestionMode,
  pub compression_level: Option<Level>,
  pub compress_disabled: bool,
  pub delete: bool,
  pub dry_run: bool,
  pub progress: bool,
  pub watch_debounce_ms: u64,
  pub io_timeout: Duration,
  pub stall_timeout: Duration,
  /// Directional AEAD key material for non-SSH transports.
  pub session_key: Option<SessionKey>,
}

impl SyncConfig {
  /// Creates a default configuration rooted at `root`.
  #[must_use]
  pub fn new(root: PathBuf) -> Self {
    let mut mp = MpConfig::default();
    // A sync session moves a large backlog immediately, so 10 MSS of slow
    // start wastes an RTT per 12 KiB. Start at 16 MSS; 24 MSS leaves a small
    // 128 KiB transfer on one path instead of spreading it across all four.
    mp.cc.initial_cwnd = 16 * MSS_BYTE;
    mp.max_wnd = WND_MAX_SYNC;
    // A single incompressible chunk can reach CHUNK_HARD_MAX (8 MiB), and the
    // per-stream queue rejects a whole message larger than its cap, so this
    // must stay above one legal frame. 16 MiB also matches the network window
    // and covers BDP on a 100 ms, 1 Gbps path.
    mp.tx_buf_max = WND_MAX_SYNC;
    mp.recv_wnd_max = WND_MAX_SYNC;
    Self {
      root,
      subdir: None,
      mode: SyncMode::Bidi,
      conflict_policy: ConflictPolicy::Newest,
      respect_gitignore: true,
      ignore_file: Some(PathBuf::from(DEFAULT_IGNORE_FILE)),
      ignore_rule_li: Vec::new(),
      seed_policy: SeedPolicy::GroupOnly,
      upload_limit_kbps: 0,
      rule_li: Vec::new(),
      pin_cpu: true,
      worker_cnt: 0,
      port_cnt: DEFAULT_UDP_PORT_CNT,
      tcp_conn_cnt: DEFAULT_TCP_CONN_CNT,
      mp,
      cc_mode: CongestionMode::Highspeed,
      compression_level: None,
      compress_disabled: false,
      delete: false,
      dry_run: false,
      progress: false,
      watch_debounce_ms: 100,
      io_timeout: Duration::from_secs(30),
      stall_timeout: Duration::from_secs(DEFAULT_STALL_TIMEOUT_SECS),
      session_key: None,
    }
  }
}

impl Default for SyncConfig {
  fn default() -> Self {
    Self::new(PathBuf::from("."))
  }
}

/// Summary telemetry reported after a sync pass or subscription close.
#[derive(Clone, Debug)]
pub struct SyncStats {
  pub elapsed_ms: u64,
  pub total_files: u64,
  pub logical_bytes: u64,
  pub wire_bytes: u64,
  pub compressed_bytes: u64,
  pub reused_bytes: u64,
  pub throughput_mbps: f64,
  pub cc_mode: CongestionMode,
  pub ports_used: usize,
  pub loss_retransmits: u64,
  pub loss_ppm: u32,
  pub root_digest: PayloadDigest,
  pub pack_frame_cnt: u64,
  pub data_frame_cnt: u64,
  pub raw_frame_cnt: u64,
  pub zstd_frame_cnt: u64,
  pub conflict_cnt: u64,
  pub dry_run: bool,
  pub planned_push_li: Vec<String>,
  pub planned_pull_li: Vec<String>,
  pub planned_delete_li: Vec<String>,
}

/// Counts active UDP data ports having positive TX delivered or RX accepted payload.
pub(crate) fn active_port_cnt<L: AsyncLink<SlabPage> + 'static>(conn: &HioMpConn<L>) -> usize {
  let delivered_li = conn.path_delivered_li();
  let rx_li = conn.path_rx_byte_li();
  delivered_li
    .iter()
    .zip(rx_li.iter())
    .filter(|&(&tx, &rx)| tx > 0 || rx > 0)
    .count()
    .max(1)
}

/// Binds a multi-port multipath listener ready for [`serve_conn`].
pub async fn bind_listener(
  listen_addr: SocketAddr,
  cfg: &SyncConfig,
) -> Result<HioMpConn<SecureLink>> {
  let link_li = HioUdpLink::bind_pool(listen_addr, cfg.port_cnt.max(1))?
    .into_iter()
    .map(|link| tune_server_link(link, cfg.pin_cpu))
    .collect();
  wrap_server_links(link_li, cfg)
}

/// Binds a multi-port multipath listener on exact local addresses (preserving
/// OS-assigned random ports across multi-session `serve` restarts).
pub async fn bind_listener_addr_li(
  addr_li: &[SocketAddr],
  cfg: &SyncConfig,
) -> Result<HioMpConn<SecureLink>> {
  let link_li = HioUdpLink::bind_addr_li(addr_li)?
    .into_iter()
    .map(|link| tune_server_link(link, cfg.pin_cpu))
    .collect();
  wrap_server_links(link_li, cfg)
}

fn wrap_server_links(link_li: Vec<HioUdpLink>, cfg: &SyncConfig) -> Result<HioMpConn<SecureLink>> {
  let key = SessionKey::resolve(&cfg.session_key);
  let secure_li: Vec<SecureLink> = link_li
    .into_iter()
    .map(|link| key.wrap_udp(link, false))
    .collect();
  let mut mp = cfg.mp.clone();
  let jumbo = cfg.pin_cpu
    && secure_li
      .first()
      .and_then(|link| link.meta().local.to_socket_addr().ok())
      .is_some_and(|addr| addr.ip().is_loopback());
  tune_loopback_mtu(&mut mp, jumbo);
  Ok(HioMpConn::listen(secure_li, mp)?)
}

/// Serves one sync session on a pre-bound or accepted `HioMpConn`.
pub async fn serve_conn<L: AsyncLink<SlabPage> + 'static, A: SyncAuth + 'static>(
  conn: HioMpConn<L>,
  cfg: SyncConfig,
  auth: A,
) -> Result<SyncStats> {
  server::run_server_conn(conn, cfg, auth).await
}

/// Binds `listen_addr` with `cfg.port_cnt` UDP ports and serves one session.
pub async fn serve_sync<A: SyncAuth + 'static>(
  listen_addr: SocketAddr,
  cfg: SyncConfig,
  auth: A,
) -> Result<SyncStats> {
  let conn = bind_listener(listen_addr, &cfg).await?;
  serve_conn(conn, cfg, auth).await
}

/// Connects to `peer_addr_li` and runs a one-shot client push (`SyncMode::Push`).
pub async fn run_push<A: SyncAuth + 'static>(
  peer_addr_li: Vec<LinkAddr>,
  mut cfg: SyncConfig,
  auth: A,
) -> Result<SyncStats> {
  cfg.mode = SyncMode::Push;
  run_client_mode(peer_addr_li, cfg, auth).await
}

/// Connects to `peer_addr_li` and runs a one-shot client pull (`SyncMode::Pull`).
pub async fn run_pull<A: SyncAuth + 'static>(
  peer_addr_li: Vec<LinkAddr>,
  mut cfg: SyncConfig,
  auth: A,
) -> Result<SyncStats> {
  cfg.mode = SyncMode::Pull;
  run_client_mode(peer_addr_li, cfg, auth).await
}

/// Connects to `peer_addr_li` and runs a bidirectional sync (`SyncMode::Bidi`).
pub async fn run_bidi_sync<A: SyncAuth + 'static>(
  peer_addr_li: Vec<LinkAddr>,
  mut cfg: SyncConfig,
  auth: A,
) -> Result<SyncStats> {
  cfg.mode = SyncMode::Bidi;
  run_client_mode(peer_addr_li, cfg, auth).await
}

/// Connects UDP links with loopback jumbo-MTU tuning and AEAD session wrapping.
pub(crate) fn connect_client_conn(
  peer_addr_li: Vec<LinkAddr>,
  cfg: &mut SyncConfig,
) -> Result<HioMpConn<SecureLink>> {
  let peer_loopback = peer_addr_li
    .first()
    .and_then(|a| a.to_socket_addr().ok())
    .is_some_and(|peer| peer.ip().is_loopback());
  let jumbo = cfg.pin_cpu && peer_loopback;
  tune_loopback_mtu(&mut cfg.mp, jumbo);
  let bind_addr: SocketAddr = if peer_addr_li
    .first()
    .and_then(|a| a.to_socket_addr().ok())
    .is_some_and(|sa| sa.is_ipv6())
  {
    SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0)
  } else {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0)
  };
  let link_li: Vec<HioUdpLink> = HioUdpLink::bind_pool(bind_addr, cfg.port_cnt.max(1))?
    .into_iter()
    .map(|link| tune_link_mtu(link, jumbo))
    .collect();
  let key = SessionKey::resolve(&cfg.session_key);
  let secure_li = link_li
    .into_iter()
    .map(|link| key.wrap_udp(link, true))
    .collect();
  Ok(HioMpConn::connect(secure_li, peer_addr_li, cfg.mp.clone())?)
}

async fn run_client_mode<A: SyncAuth + 'static>(
  peer_addr_li: Vec<LinkAddr>,
  mut cfg: SyncConfig,
  auth: A,
) -> Result<SyncStats> {
  let conn = connect_client_conn(peer_addr_li, &mut cfg)?;
  client::run_client_conn(conn, cfg, auth).await
}

/// Runs [`run_push`] inside a Core-0-pinned `hio` I/O runtime.
pub fn run_push_blocking<A: SyncAuth + 'static>(
  peer_addr_li: Vec<LinkAddr>,
  cfg: SyncConfig,
  auth: A,
) -> Result<SyncStats> {
  let rt = build_io_runtime(cfg.pin_cpu)?;
  rt.block_on(run_push(peer_addr_li, cfg, auth))
}

/// Runs [`run_pull`] inside a Core-0-pinned `hio` I/O runtime.
pub fn run_pull_blocking<A: SyncAuth + 'static>(
  peer_addr_li: Vec<LinkAddr>,
  cfg: SyncConfig,
  auth: A,
) -> Result<SyncStats> {
  let rt = build_io_runtime(cfg.pin_cpu)?;
  rt.block_on(run_pull(peer_addr_li, cfg, auth))
}

/// Runs [`run_bidi_sync`] inside a Core-0-pinned `hio` I/O runtime.
pub fn run_bidi_sync_blocking<A: SyncAuth + 'static>(
  peer_addr_li: Vec<LinkAddr>,
  cfg: SyncConfig,
  auth: A,
) -> Result<SyncStats> {
  let rt = build_io_runtime(cfg.pin_cpu)?;
  rt.block_on(run_bidi_sync(peer_addr_li, cfg, auth))
}
