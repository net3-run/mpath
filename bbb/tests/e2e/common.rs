//! Shared fixtures for the `bbb` end-to-end tests: temp dirs, a daemon thread,
//! IPC session setup, SSP screen assertions and binary discovery.

use std::{
  env, fs,
  net::{IpAddr, Ipv4Addr, SocketAddr},
  path::{Path, PathBuf},
  process,
  sync::mpsc::{RecvTimeoutError, channel},
  thread::{self, JoinHandle},
  time::{Duration, Instant},
};

use aok::{OK, Result, anyhow};
use bbb::{
  daemon::{DaemonCfg, DaemonReadyInfo, run_daemon},
  ipc::{IpcReq, IpcResp, SessionMode, recv_ipc, send_ipc},
};
use bbb_term::{Screen, SspClient};
use ctor::ctor;
use hio::{
  Runtime, chan::oneshot, net::current_net_core, spawn_local, time::timeout, uds::UnixStream,
};
use mpath_core::{MpConfig, Role};
use mpath_hio::{HioLink, HioMpConn, SlabPage, dial_mux_tcp};
use mpath_link::LinkAddr;
use mpath_obfs::{ObfsKey, ObfsLink};
use mpath_punch::PunchedPath;

pub(crate) type TestConn = HioMpConn<ObfsLink<HioLink, SlabPage>>;

#[ctor(unsafe)]
fn init() {
  log_init::init();
}

pub(crate) struct TempDir(PathBuf);

impl TempDir {
  pub(crate) fn new(label: &str) -> Result<Self> {
    let mut rnd = [0u8; 8];
    getrandom::fill(&mut rnd).map_err(|e| anyhow!("getrandom: {e}"))?;
    let id = format!("{:016x}", u64::from_le_bytes(rnd));
    #[cfg(unix)]
    let base = if Path::new("/tmp").is_dir() {
      PathBuf::from("/tmp")
    } else {
      env::temp_dir()
    };
    #[cfg(not(unix))]
    let base = env::temp_dir();
    let short_id = &id[..8];
    let dir = if cfg!(unix) {
      base.join(format!("bbb-{}-{short_id}", process::id()))
    } else {
      base.join(format!("bbb-e2e-{label}-{}-{short_id}", process::id()))
    };
    let _ = label;
    fs::create_dir_all(&dir)?;
    Ok(Self(dir))
  }

  pub(crate) fn path(&self) -> &Path {
    &self.0
  }
}

impl Drop for TempDir {
  fn drop(&mut self) {
    let _ = fs::remove_dir_all(&self.0);
  }
}

type DaemonSpawn = (DaemonReadyInfo, JoinHandle<bbb::Result<()>>);

pub(crate) fn spawn_test_daemon(sock_path: PathBuf, daemon_idle_sec: u64) -> Result<DaemonSpawn> {
  let (tx, rx) = channel();
  let sock_c = sock_path.clone();
  let handle = thread::spawn(move || {
    Runtime::new()?.block_on(async move {
      let (ready_tx, ready_rx) = oneshot::channel();
      spawn_local(async move {
        if let Ok(info) = ready_rx.await {
          let _ = tx.send(info);
        }
      })
      .detach();
      run_daemon(
        DaemonCfg {
          sock_path: sock_c,
          port_cnt: 1,
          daemon_idle_sec,
          loopback_ip: Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
        },
        Some(ready_tx),
      )
      .await
    })
  });
  let info = match rx.recv_timeout(Duration::from_secs(5)) {
    Ok(info) => info,
    Err(RecvTimeoutError::Disconnected) => {
      let res = handle
        .join()
        .map_err(|_| anyhow!("daemon thread panicked before ready"))?;
      return Err(anyhow!(
        "daemon exited before ready on {}: {res:?}",
        sock_path.display()
      ));
    }
    Err(RecvTimeoutError::Timeout) => {
      return Err(anyhow!(
        "daemon startup timed out waiting for {}",
        sock_path.display()
      ));
    }
  };
  Ok((info, handle))
}

pub(crate) async fn ipc_create_session(
  sock_path: &Path,
  uuid: [u8; 16],
  mode: SessionMode,
  idle_timeout_sec: u64,
) -> Result<()> {
  let mut stream = UnixStream::connect(current_net_core(), sock_path).await?;
  send_ipc(
    &mut stream,
    &IpcReq::CreateSession {
      uuid,
      mode,
      idle_timeout_sec,
      peer_visible_ip: Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
      client_prof_byte_li: Vec::new(),
      rebootstrap: false,
    },
  )
  .await?;
  match recv_ipc::<IpcResp>(&mut stream).await? {
    IpcResp::SessionCreated { ok: true, .. } => OK,
    IpcResp::SessionCreated { err_msg, .. } => Err(anyhow!("create session failed: {err_msg}")),
    other => Err(anyhow!("unexpected ipc response: {other:?}")),
  }
}

pub(crate) fn screen_text(screen: &Screen) -> String {
  let mut out = String::new();
  for row in screen.active_row_iter() {
    let line: String = row
      .cell_li
      .iter()
      .filter(|c| !c.is_wide_cont())
      .map(|c| c.ch)
      .collect();
    out.push_str(line.trim_end());
    out.push('\n');
  }
  out
}

pub(crate) async fn send_pty_line(conn: &TestConn, ssp: &mut SspClient, line: &str) -> Result<()> {
  let _seq = ssp.queue_key(line.as_bytes());
  if let Some(pkt) = ssp.build_user_msg(false, Instant::now()) {
    conn.send_datagram(pkt).await?;
  }
  OK
}

pub(crate) async fn wait_screen_contains(
  conn: &TestConn,
  ssp: &mut SspClient,
  needle: &str,
  dur: Duration,
) -> Result<String> {
  let deadline = Instant::now() + dur;
  loop {
    let text = screen_text(ssp.screen());
    if text.contains(needle) {
      return Ok(text);
    }
    let rem = deadline.saturating_duration_since(Instant::now());
    if rem.is_zero() {
      return Err(anyhow!("timed out waiting for '{needle}'; screen:\n{text}"));
    }
    if let Ok(Some(frag)) = timeout(rem.min(Duration::from_millis(100)), conn.recv_datagram()).await
    {
      let _ = ssp.on_wire_fragment(&frag);
    }
    if let Some(hb) = ssp.build_user_msg(true, Instant::now()) {
      let _ = conn.try_send_datagram(hb);
    }
  }
}

pub(crate) fn locate_bbb_bin() -> Result<PathBuf> {
  if let Some(p) = option_env!("CARGO_BIN_EXE_bbb") {
    let pb = PathBuf::from(p);
    if pb.is_file() {
      return Ok(pb);
    }
  }
  let cur = env::current_exe()?;
  let dir = cur.parent().expect("test parent");
  let bin_name = if cfg!(windows) { "bbb.exe" } else { "bbb" };
  let sibling = dir.join(bin_name);
  if sibling.is_file() {
    return Ok(sibling);
  }
  let helper_pat = "_cli_helper";
  if let Ok(rd) = fs::read_dir(dir) {
    for entry in rd.flatten() {
      let path = entry.path();
      if path.is_file()
        && path
          .file_name()
          .and_then(|n| n.to_str())
          .is_some_and(|n| n.contains(helper_pat))
      {
        return Ok(path);
      }
    }
  }
  let alt = dir.parent().unwrap_or(dir).join(bin_name);
  if alt.is_file() {
    return Ok(alt);
  }
  let st = process::Command::new("cargo")
    .args(["build", "-p", "bbb", "--bin", "bbb"])
    .status()?;
  assert!(st.success());
  Ok(alt)
}

pub(crate) fn pty_wait_dur() -> Duration {
  Duration::from_secs(if cfg!(windows) { 15 } else { 5 })
}

pub(crate) fn pty_sh_mode(col_cnt: u16, row_cnt: u16) -> SessionMode {
  SessionMode::Pty {
    col_cnt,
    row_cnt,
    cmd_li: if cfg!(unix) {
      vec!["sh".to_string()]
    } else {
      Vec::new()
    },
  }
}

/// Opens a loopback mux connection over the daemon's plain TCP listener.
pub(crate) async fn connect_tcp_loopback(port: u16, key: ObfsKey) -> Result<TestConn> {
  let sa = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
  let tcp = dial_mux_tcp(sa, key, Duration::from_secs(5)).await?;
  let link = ObfsLink::new(HioLink::Tcp(tcp.into_inner()), key, true);
  let conn = HioMpConn::from_punched(
    Role::Client,
    vec![PunchedPath {
      link,
      remote: LinkAddr::from_tcp_addr(sa),
      rtt: Duration::from_millis(2),
    }],
    MpConfig {
      idle_timeout: Duration::ZERO,
      ..Default::default()
    },
  )?;
  conn.wait_established(Duration::from_secs(5)).await?;
  Ok(conn)
}
