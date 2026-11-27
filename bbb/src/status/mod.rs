//! Process status snapshots published into the user runtime directory.
//!
//! Every `bbb` process (daemon and each client session) rewrites one small
//! versioned file per second, and `bbb --status` renders them. This keeps the
//! diagnostics path completely out of the session transports: no extra IPC verb,
//! no protocol version skew with a daemon that is already running, and status
//! stays readable even when the daemon is wedged or the network is down.

use std::{
  fs,
  path::{Path, PathBuf},
  time::{Duration, SystemTime, UNIX_EPOCH},
};

use mpath_codec::{
  Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer, decode_exact,
  encode_to_vec,
};
use mpath_link::LinkAddr;

use crate::ipc::pid_alive;

mod cmd;
mod render;
mod ticker;

pub use cmd::{StatusOpt, run_status};
pub use render::{human, json};
pub use ticker::{ClientPub, PubCtx};

/// Snapshot layout version; a file written by another version is ignored.
pub const STATUS_VER: u64 = 1;
/// Directory (next to the daemon socket) holding one file per process.
const STATUS_DIR_NAME: &str = "bbb-stat";
const STATUS_FILE_EXT: &str = "stat";
/// Upper bound for one encoded snapshot; snapshots are tiny, so anything larger is corrupt.
const STATUS_FILE_MAX: usize = 64 * 1024;
/// Bit flags packed into [`PathRow`].
const PATH_FLAG_RELIABLE: u8 = 1 << 0;
const PATH_FLAG_IPV6: u8 = 1 << 1;
/// Snapshot body discriminants.
const BODY_DAEMON: u8 = 1;
const BODY_CLIENT: u8 = 2;
/// Snapshots older than this are pruned, covering processes killed without cleanup.
const STATUS_STALE_AFTER: Duration = Duration::from_secs(30);
const MAX_PORT_CNT: usize = 16;
const MAX_PATH_CNT: usize = 32;
const MAX_LABEL_LEN: usize = 128;
/// How often a live process refreshes its snapshot while a session looks healthy.
pub const PUBLISH_INTERVAL: Duration = Duration::from_secs(1);

/// Session flavor of one client process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientKind {
  Exec,
  Pty,
}

impl ClientKind {
  /// Stable code stored in snapshots.
  #[must_use]
  pub const fn code(self) -> u8 {
    match self {
      Self::Exec => 0,
      Self::Pty => 1,
    }
  }

  const fn from_code(code: u8) -> Option<Self> {
    match code {
      0 => Some(Self::Exec),
      1 => Some(Self::Pty),
      _ => None,
    }
  }

  /// Short label for tables.
  #[must_use]
  pub const fn label(self) -> &'static str {
    match self {
      Self::Exec => "exec",
      Self::Pty => "pty",
    }
  }
}

/// Session phase reported by a client process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientPhase {
  Connecting,
  Connected,
  Reconnecting,
  Closed,
}

impl ClientPhase {
  /// Stable code stored in snapshots.
  #[must_use]
  pub const fn code(self) -> u8 {
    match self {
      Self::Connecting => 0,
      Self::Connected => 1,
      Self::Reconnecting => 2,
      Self::Closed => 3,
    }
  }

  const fn from_code(code: u8) -> Option<Self> {
    match code {
      0 => Some(Self::Connecting),
      1 => Some(Self::Connected),
      2 => Some(Self::Reconnecting),
      3 => Some(Self::Closed),
      _ => None,
    }
  }

  /// Short label for tables.
  #[must_use]
  pub const fn label(self) -> &'static str {
    match self {
      Self::Connecting => "connecting",
      Self::Connected => "connected",
      Self::Reconnecting => "reconnecting",
      Self::Closed => "closed",
    }
  }
}

/// One multipath lane as published by a client process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PathRow {
  pub slot: u8,
  /// `mpath_core::PathState::code()` value.
  pub state: u8,
  pub reliable: bool,
  pub ipv6: bool,
  pub srtt_us: u32,
  pub loss_ppm: u32,
  pub cwnd: u64,
  pub inflight: u64,
  pub tx_byte: u64,
  pub rx_byte: u64,
  pub mtu: u16,
  pub local: Option<LinkAddr>,
  pub remote: LinkAddr,
}

/// Daemon-side snapshot: listeners, session count, idle policy.
#[derive(Clone, Debug, Default)]
pub struct DaemonStat {
  pub pid: u32,
  pub start_unix: u64,
  pub sock_path: String,
  pub udp_port_li: Vec<u16>,
  pub tcp_port_li: Vec<u16>,
  pub session_cnt: u32,
  pub active_cnt: u32,
  pub idle_timeout_sec: u64,
}

/// Client-side snapshot: peer, phase, transport counters and lane table.
#[derive(Clone, Debug, Default)]
pub struct ClientStat {
  pub pid: u32,
  pub start_unix: u64,
  pub uuid: [u8; 16],
  pub peer: String,
  pub mode: u8,
  pub phase: u8,
  pub tcp_only: bool,
  pub age_sec: u64,
  /// Milliseconds since the last authenticated inbound datagram.
  pub silence_ms: u32,
  pub srtt_us: u32,
  pub loss_ppm: u32,
  pub tx_byte: u64,
  pub rx_byte: u64,
  pub roam_attempt_cnt: u16,
  /// Seconds until the next automatic re-punch, `0` when none is scheduled.
  pub roam_retry_sec: u32,
  pub path_li: Vec<PathRow>,
}

/// Body of one published snapshot file.
#[derive(Clone, Debug)]
pub enum StatBody {
  Daemon(DaemonStat),
  Client(ClientStat),
}

/// One decoded snapshot file.
#[derive(Clone, Debug)]
pub struct StatFile {
  pub stamp_unix: u64,
  pub body: StatBody,
}

impl StatFile {
  fn pid(&self) -> u32 {
    match &self.body {
      StatBody::Daemon(d) => d.pid,
      StatBody::Client(c) => c.pid,
    }
  }
}

fn encode_link_addr(addr: &Option<LinkAddr>, w: &mut Writer<'_>) -> CodecResult<()> {
  match addr {
    Some(a) => {
      w.bool(true)?;
      a.encode(w)
    }
    None => w.bool(false),
  }
}

fn decode_link_addr(r: &mut Reader<'_>) -> CodecResult<Option<LinkAddr>> {
  if r.bool()? {
    Ok(Some(LinkAddr::decode(r)?))
  } else {
    Ok(None)
  }
}

fn encode_port_li(w: &mut Writer<'_>, port_li: &[u16]) -> CodecResult<()> {
  let cnt = port_li.len().min(MAX_PORT_CNT);
  w.u8(cnt as u8)?;
  for port in &port_li[..cnt] {
    w.u16_be(*port)?;
  }
  Ok(())
}

fn decode_port_li(r: &mut Reader<'_>) -> CodecResult<Vec<u16>> {
  let cnt = usize::from(r.u8()?);
  if cnt > MAX_PORT_CNT {
    // A count beyond the fixed limit is a corrupt field, not a truncation.
    return Err(CodecError::Enum);
  }
  let mut out = Vec::with_capacity(cnt);
  for _ in 0..cnt {
    out.push(r.u16_be()?);
  }
  Ok(out)
}

fn encode_label(w: &mut Writer<'_>, label: &str) -> CodecResult<()> {
  let bytes = label.as_bytes();
  let len = bytes.len().min(MAX_LABEL_LEN);
  // `str::get` keeps the cut on a UTF-8 boundary instead of producing invalid text.
  let cut = label.get(..len).unwrap_or(label);
  cut.encode(w)
}

fn decode_label(r: &mut Reader<'_>) -> CodecResult<String> {
  let label = String::decode(r)?;
  if label.len() > MAX_LABEL_LEN {
    return Err(CodecError::Enum);
  }
  Ok(label)
}

impl Encode for PathRow {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u8(self.slot)?;
    w.u8(self.state)?;
    let mut flags = 0u8;
    if self.reliable {
      flags |= PATH_FLAG_RELIABLE;
    }
    if self.ipv6 {
      flags |= PATH_FLAG_IPV6;
    }
    w.u8(flags)?;
    w.u32_be(self.srtt_us)?;
    w.u32_be(self.loss_ppm)?;
    w.u64_be(self.cwnd)?;
    w.u64_be(self.inflight)?;
    w.u64_be(self.tx_byte)?;
    w.u64_be(self.rx_byte)?;
    w.u16_be(self.mtu)?;
    encode_link_addr(&self.local, w)?;
    self.remote.encode(w)
  }
}

impl<'de> Decode<'de> for PathRow {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    let slot = r.u8()?;
    let state = r.u8()?;
    let flags = r.u8()?;
    let srtt_us = r.u32_be()?;
    let loss_ppm = r.u32_be()?;
    let cwnd = r.u64_be()?;
    let inflight = r.u64_be()?;
    let tx_byte = r.u64_be()?;
    let rx_byte = r.u64_be()?;
    let mtu = r.u16_be()?;
    let local = decode_link_addr(r)?;
    let remote = LinkAddr::decode(r)?;
    Ok(Self {
      slot,
      state,
      reliable: flags & PATH_FLAG_RELIABLE != 0,
      ipv6: flags & PATH_FLAG_IPV6 != 0,
      srtt_us,
      loss_ppm,
      cwnd,
      inflight,
      tx_byte,
      rx_byte,
      mtu,
      local,
      remote,
    })
  }
}

impl Encode for DaemonStat {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u32_be(self.pid)?;
    w.u64_be(self.start_unix)?;
    encode_label(w, &self.sock_path)?;
    encode_port_li(w, &self.udp_port_li)?;
    encode_port_li(w, &self.tcp_port_li)?;
    w.u32_be(self.session_cnt)?;
    w.u32_be(self.active_cnt)?;
    w.u64_be(self.idle_timeout_sec)
  }
}

impl<'de> Decode<'de> for DaemonStat {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self {
      pid: r.u32_be()?,
      start_unix: r.u64_be()?,
      sock_path: decode_label(r)?,
      udp_port_li: decode_port_li(r)?,
      tcp_port_li: decode_port_li(r)?,
      session_cnt: r.u32_be()?,
      active_cnt: r.u32_be()?,
      idle_timeout_sec: r.u64_be()?,
    })
  }
}

impl Encode for ClientStat {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u32_be(self.pid)?;
    w.u64_be(self.start_unix)?;
    w.buf(&self.uuid)?;
    encode_label(w, &self.peer)?;
    w.u8(self.mode)?;
    w.u8(self.phase)?;
    w.bool(self.tcp_only)?;
    w.u64_be(self.age_sec)?;
    w.u32_be(self.silence_ms)?;
    w.u32_be(self.srtt_us)?;
    w.u32_be(self.loss_ppm)?;
    w.u64_be(self.tx_byte)?;
    w.u64_be(self.rx_byte)?;
    w.u16_be(self.roam_attempt_cnt)?;
    w.u32_be(self.roam_retry_sec)?;
    let cnt = self.path_li.len().min(MAX_PATH_CNT);
    w.u8(cnt as u8)?;
    for path in &self.path_li[..cnt] {
      path.encode(w)?;
    }
    Ok(())
  }
}

impl<'de> Decode<'de> for ClientStat {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    let pid = r.u32_be()?;
    let start_unix = r.u64_be()?;
    let uuid: [u8; 16] = r.array()?;
    let peer = decode_label(r)?;
    let mode = r.u8()?;
    let phase = r.u8()?;
    let tcp_only = r.bool()?;
    let age_sec = r.u64_be()?;
    let silence_ms = r.u32_be()?;
    let srtt_us = r.u32_be()?;
    let loss_ppm = r.u32_be()?;
    let tx_byte = r.u64_be()?;
    let rx_byte = r.u64_be()?;
    let roam_attempt_cnt = r.u16_be()?;
    let roam_retry_sec = r.u32_be()?;
    let cnt = usize::from(r.u8()?);
    if cnt > MAX_PATH_CNT {
      return Err(CodecError::Enum);
    }
    let mut path_li = Vec::with_capacity(cnt);
    for _ in 0..cnt {
      path_li.push(PathRow::decode(r)?);
    }
    Ok(Self {
      pid,
      start_unix,
      uuid,
      peer,
      mode,
      phase,
      tcp_only,
      age_sec,
      silence_ms,
      srtt_us,
      loss_ppm,
      tx_byte,
      rx_byte,
      roam_attempt_cnt,
      roam_retry_sec,
      path_li,
    })
  }
}

impl Encode for StatFile {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.varint(STATUS_VER)?;
    w.u64_be(self.stamp_unix)?;
    match &self.body {
      StatBody::Daemon(d) => {
        w.u8(BODY_DAEMON)?;
        d.encode(w)
      }
      StatBody::Client(c) => {
        w.u8(BODY_CLIENT)?;
        c.encode(w)
      }
    }
  }
}

impl<'de> Decode<'de> for StatFile {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    let stamp_unix = r.u64_be()?;
    let body = match r.u8()? {
      BODY_DAEMON => StatBody::Daemon(DaemonStat::decode(r)?),
      BODY_CLIENT => StatBody::Client(ClientStat::decode(r)?),
      _ => return Err(CodecError::Enum),
    };
    Ok(Self { stamp_unix, body })
  }
}

/// Decodes one snapshot, rejecting files written by another [`STATUS_VER`].
fn decode_snapshot(raw: &[u8]) -> Option<StatFile> {
  let mut r = Reader::new(raw);
  if r.varint().ok()? != STATUS_VER {
    return None;
  }
  decode_exact(r.take_rest()).ok()
}

/// Current wall-clock time as seconds since the Unix epoch.
#[must_use]
pub fn unix_now() -> u64 {
  SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map_or(0, |d| d.as_secs())
}

/// Directory holding status snapshots for the daemon reachable at `sock_path`.
#[must_use]
pub fn status_dir(sock_path: &Path) -> PathBuf {
  let parent = sock_path.parent().unwrap_or_else(|| Path::new("."));
  parent.join(STATUS_DIR_NAME)
}

fn status_file_path(sock_path: &Path, pid: u32) -> PathBuf {
  status_dir(sock_path).join(format!("{pid}.{STATUS_FILE_EXT}"))
}

/// Publishes `body` for the current process, atomically replacing the previous snapshot.
///
/// Status must never break a session, so every failure is silently ignored.
pub fn publish(sock_path: &Path, body: StatBody) {
  let dir = status_dir(sock_path);
  if fs::create_dir_all(&dir).is_err() {
    return;
  }
  let pid = match &body {
    StatBody::Daemon(d) => d.pid,
    StatBody::Client(c) => c.pid,
  };
  let snap = StatFile {
    stamp_unix: unix_now(),
    body,
  };
  let Ok(raw) = encode_to_vec(&snap, STATUS_FILE_MAX) else {
    return;
  };
  let path = status_file_path(sock_path, pid);
  let mut tmp = path.clone().into_os_string();
  tmp.push(".tmp");
  let tmp = PathBuf::from(tmp);
  if fs::write(&tmp, &raw).is_err() || fs::rename(&tmp, &path).is_err() {
    let _ = fs::remove_file(&tmp);
  }
}

/// Loads every live snapshot for `sock_path`, pruning files of dead processes.
#[must_use]
pub fn load_all(sock_path: &Path) -> Vec<StatFile> {
  let dir = status_dir(sock_path);
  let Ok(entry_li) = fs::read_dir(&dir) else {
    return Vec::new();
  };
  let now = unix_now();
  let mut out = Vec::new();
  for entry in entry_li.flatten() {
    let path = entry.path();
    if path.extension().and_then(|e| e.to_str()) != Some(STATUS_FILE_EXT) {
      continue;
    }
    let Ok(raw) = fs::read(&path) else {
      continue;
    };
    let Some(snap) = decode_snapshot(&raw) else {
      // Corrupt or written by another version: drop it so it stops shadowing live rows.
      let _ = fs::remove_file(&path);
      continue;
    };
    let stale =
      now.saturating_sub(snap.stamp_unix) > STATUS_STALE_AFTER.as_secs() || !pid_alive(snap.pid());
    if stale {
      let _ = fs::remove_file(&path);
      continue;
    }
    out.push(snap);
  }
  out.sort_by_key(|s| s.pid());
  out
}

/// Rendered view of all snapshots for one host.
#[derive(Clone, Debug, Default)]
pub struct Report {
  pub daemon_li: Vec<DaemonStat>,
  pub client_li: Vec<ClientStat>,
}

impl Report {
  /// Splits loaded snapshot files into daemon and client lists.
  #[must_use]
  pub fn from_file_li(file_li: Vec<StatFile>) -> Self {
    let mut report = Self::default();
    for file in file_li {
      match file.body {
        StatBody::Daemon(d) => report.daemon_li.push(d),
        StatBody::Client(c) => report.client_li.push(c),
      }
    }
    report
  }

  /// True when nothing was published, i.e. no `bbb` process is running.
  #[must_use]
  pub fn is_empty(&self) -> bool {
    self.daemon_li.is_empty() && self.client_li.is_empty()
  }
}

/// Removes the snapshot of `pid`, used when a process shuts down cleanly.
pub fn remove(sock_path: &Path, pid: u32) {
  let _ = fs::remove_file(status_file_path(sock_path, pid));
}

/// Loads the snapshots published for the daemon reachable at `sock_path`.
#[must_use]
pub fn collect(sock_path: &Path) -> Report {
  Report::from_file_li(load_all(sock_path))
}
