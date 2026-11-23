mod client;
mod common;
mod server;
mod session;

use std::{
  net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
  path::PathBuf,
  time::Duration,
};

use autozstd::Level;
pub use client::run_client_conn;
use mpath_cc::CongestionMode;
use mpath_compio::{CompioMpConn, CompioMpListener, CompioUdpLink, SlabPage};
use mpath_core::MpConfig;
use mpath_link::{AsyncLink, LinkAddr};
pub use session::SubscriptionSession;

use crate::{
  Result,
  auth::{SeedPolicy, SyncAuth},
  ignore::DEFAULT_IGNORE_FILE,
  model::{Path as WillowPath, PayloadDigest},
  pipeline::build_io_runtime,
  proto::{ConflictPolicy, SyncMode, SyncPathRule},
};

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
  pub mp: MpConfig,
  pub cc_mode: CongestionMode,
  pub compression_level: Option<Level>,
  pub compress_disabled: bool,
  pub delete: bool,
  pub dry_run: bool,
  pub watch_debounce_ms: u64,
  pub io_timeout: Duration,
}

impl SyncConfig {
  /// Creates a default configuration rooted at `root`.
  #[must_use]
  pub fn new(root: PathBuf) -> Self {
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
      port_cnt: 4,
      mp: MpConfig::default(),
      cc_mode: CongestionMode::Highspeed,
      compression_level: None,
      compress_disabled: false,
      delete: false,
      dry_run: false,
      watch_debounce_ms: 100,
      io_timeout: Duration::from_secs(30),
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
pub(crate) fn active_port_cnt<L: AsyncLink<SlabPage> + 'static>(conn: &CompioMpConn<L>) -> usize {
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
) -> Result<CompioMpConn<CompioUdpLink>> {
  let conn = CompioMpListener::plan(listen_addr, cfg.port_cnt.max(1), cfg.mp.clone())
    .accept()
    .await?;
  Ok(conn)
}

/// Serves one sync session on a pre-bound or accepted `CompioMpConn`.
pub async fn serve_conn<L: AsyncLink<SlabPage> + 'static, A: SyncAuth + 'static>(
  conn: CompioMpConn<L>,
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

async fn run_client_mode<A: SyncAuth + 'static>(
  peer_addr_li: Vec<LinkAddr>,
  cfg: SyncConfig,
  auth: A,
) -> Result<SyncStats> {
  let bind_addr: SocketAddr = if peer_addr_li
    .first()
    .and_then(|a| a.to_socket_addr().ok())
    .is_some_and(|sa| sa.is_ipv6())
  {
    SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0)
  } else {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0)
  };
  let link_li = CompioUdpLink::bind_pool(bind_addr, cfg.port_cnt.max(1))?;
  let conn = CompioMpConn::connect(link_li, peer_addr_li, cfg.mp.clone())?;
  client::run_client_conn(conn, cfg, auth).await
}

/// Runs [`serve_sync`] inside a Core-0-pinned `compio` I/O runtime.
pub fn serve_sync_blocking<A: SyncAuth + 'static>(
  listen_addr: SocketAddr,
  cfg: SyncConfig,
  auth: A,
) -> Result<SyncStats> {
  let rt = build_io_runtime(cfg.pin_cpu)?;
  rt.block_on(serve_sync(listen_addr, cfg, auth))
}

/// Runs [`run_push`] inside a Core-0-pinned `compio` I/O runtime.
pub fn run_push_blocking<A: SyncAuth + 'static>(
  peer_addr_li: Vec<LinkAddr>,
  cfg: SyncConfig,
  auth: A,
) -> Result<SyncStats> {
  let rt = build_io_runtime(cfg.pin_cpu)?;
  rt.block_on(run_push(peer_addr_li, cfg, auth))
}

/// Runs [`run_pull`] inside a Core-0-pinned `compio` I/O runtime.
pub fn run_pull_blocking<A: SyncAuth + 'static>(
  peer_addr_li: Vec<LinkAddr>,
  cfg: SyncConfig,
  auth: A,
) -> Result<SyncStats> {
  let rt = build_io_runtime(cfg.pin_cpu)?;
  rt.block_on(run_pull(peer_addr_li, cfg, auth))
}

/// Runs [`run_bidi_sync`] inside a Core-0-pinned `compio` I/O runtime.
pub fn run_bidi_sync_blocking<A: SyncAuth + 'static>(
  peer_addr_li: Vec<LinkAddr>,
  cfg: SyncConfig,
  auth: A,
) -> Result<SyncStats> {
  let rt = build_io_runtime(cfg.pin_cpu)?;
  rt.block_on(run_bidi_sync(peer_addr_li, cfg, auth))
}
