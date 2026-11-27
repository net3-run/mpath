#[cfg(unix)]
use std::io::Error as IoError;
use std::{
  env,
  fs::{self, File, OpenOptions},
  net::{IpAddr, Ipv4Addr, Ipv6Addr},
  path::{Path, PathBuf},
  process::{self, Command, Stdio},
  time::{Duration, Instant},
};

use mpath_codec::{
  Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer, decode_vec_bounded,
  encode_slice, encode_u32_framed,
};
use qio::{
  buf::{ReadRentExt, WriteRentExt},
  net::current_net_core,
  time::{sleep, timeout},
  uds::UnixStream,
};

use crate::{Error, Result};

const MAX_CMD_ARG_CNT: usize = 256;
const MAX_PROF_BYTE_CNT: usize = 64 * 1024;
const MAX_IPC_FRAME_LEN: usize = 1024 * 1024;
/// Budget for one UDS connect + ping round trip.
const PING_TIMEOUT: Duration = Duration::from_millis(500);
/// Grace period between SIGTERM and SIGKILL when stopping a daemon.
const TERM_GRACE: Duration = Duration::from_millis(1500);
/// Grace period after SIGKILL before `--restart` reports failure.
const KILL_GRACE: Duration = Duration::from_secs(2);
/// Exit polling interval while waiting for a daemon to die.
const EXIT_POLL: Duration = Duration::from_millis(50);
/// The cmdline identity probe spawns `ps` on macOS, so run it every Nth poll only.
const IDENTITY_POLL_DIV: u32 = 4;
const DAEMON_READY_TIMEOUT: Duration = Duration::from_secs(8);
const DAEMON_PROTO_VER: u16 = 2;

/// Execution mode requested for one session in the shared per-user daemon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionMode {
  Pty {
    col_cnt: u16,
    row_cnt: u16,
    cmd_li: Vec<String>,
  },
  Exec {
    cmd_li: Vec<String>,
  },
}

impl Encode for SessionMode {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    match self {
      Self::Pty {
        col_cnt,
        row_cnt,
        cmd_li,
      } => {
        w.u8(1)?;
        w.u16_be(*col_cnt)?;
        w.u16_be(*row_cnt)?;
        encode_slice(w, cmd_li, MAX_CMD_ARG_CNT)
      }
      Self::Exec { cmd_li } => {
        w.u8(2)?;
        encode_slice(w, cmd_li, MAX_CMD_ARG_CNT)
      }
    }
  }
}

impl<'de> Decode<'de> for SessionMode {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    match r.u8()? {
      1 => Ok(Self::Pty {
        col_cnt: r.u16_be()?,
        row_cnt: r.u16_be()?,
        cmd_li: decode_vec_bounded(r, MAX_CMD_ARG_CNT)?,
      }),
      2 => Ok(Self::Exec {
        cmd_li: decode_vec_bounded(r, MAX_CMD_ARG_CNT)?,
      }),
      _ => Err(CodecError::Enum),
    }
  }
}

/// Encodes optional IPv4/IPv6 endpoint hint for wire transport.
pub fn encode_opt_ip(ip: Option<IpAddr>, w: &mut Writer<'_>) -> CodecResult<()> {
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

/// Decodes optional IPv4/IPv6 endpoint hint from wire transport.
pub fn decode_opt_ip(r: &mut Reader<'_>) -> CodecResult<Option<IpAddr>> {
  match r.u8()? {
    0 => Ok(None),
    4 => {
      let oct: [u8; 4] = r.array()?;
      Ok(Some(IpAddr::V4(Ipv4Addr::from(oct))))
    }
    6 => {
      let oct: [u8; 16] = r.array()?;
      Ok(Some(IpAddr::V6(Ipv6Addr::from(oct))))
    }
    _ => Err(CodecError::Enum),
  }
}

/// Request sent by `bbb --serve-session` to the per-user `bbb --daemon` over UDS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IpcReq {
  Ping,
  CreateSession {
    uuid: [u8; 16],
    mode: SessionMode,
    idle_timeout_sec: u64,
    peer_visible_ip: Option<IpAddr>,
    client_prof_byte_li: Vec<u8>,
    /// Set by a roaming client re-bootstrapping an established session.
    rebootstrap: bool,
  },
  TcpPunch {
    uuid: [u8; 16],
    peer_visible_ip: Option<IpAddr>,
    client_cand_byte_li: Vec<u8>,
  },
}

impl Encode for IpcReq {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    match self {
      Self::Ping => w.u8(1),
      Self::CreateSession {
        uuid,
        mode,
        idle_timeout_sec,
        peer_visible_ip,
        client_prof_byte_li,
        rebootstrap,
      } => {
        w.u8(2)?;
        w.buf(uuid)?;
        mode.encode(w)?;
        w.u64_be(*idle_timeout_sec)?;
        encode_opt_ip(*peer_visible_ip, w)?;
        encode_slice(w, client_prof_byte_li, MAX_PROF_BYTE_CNT)?;
        w.bool(*rebootstrap)
      }
      Self::TcpPunch {
        uuid,
        peer_visible_ip,
        client_cand_byte_li,
      } => {
        w.u8(3)?;
        w.buf(uuid)?;
        encode_opt_ip(*peer_visible_ip, w)?;
        encode_slice(w, client_cand_byte_li, MAX_PROF_BYTE_CNT)
      }
    }
  }
}

impl<'de> Decode<'de> for IpcReq {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    match r.u8()? {
      1 => Ok(Self::Ping),
      2 => {
        let uuid: [u8; 16] = r.array()?;
        let mode = SessionMode::decode(r)?;
        let idle_timeout_sec = r.u64_be()?;
        let peer_visible_ip = decode_opt_ip(r)?;
        let client_prof_byte_li = decode_vec_bounded(r, MAX_PROF_BYTE_CNT)?;
        let rebootstrap = r.bool()?;
        Ok(Self::CreateSession {
          uuid,
          mode,
          idle_timeout_sec,
          peer_visible_ip,
          client_prof_byte_li,
          rebootstrap,
        })
      }
      3 => {
        let uuid: [u8; 16] = r.array()?;
        let peer_visible_ip = decode_opt_ip(r)?;
        let client_cand_byte_li = decode_vec_bounded(r, MAX_PROF_BYTE_CNT)?;
        Ok(Self::TcpPunch {
          uuid,
          peer_visible_ip,
          client_cand_byte_li,
        })
      }
      _ => Err(CodecError::Enum),
    }
  }
}

/// Response returned by `bbb --daemon` to `bbb --serve-session` over UDS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IpcResp {
  Pong {
    pid: u32,
  },
  SessionCreated {
    ok: bool,
    err_msg: String,
    server_prof_byte_li: Vec<u8>,
    tcp_v4_port: u16,
    tcp_v6_port: u16,
    /// True when a re-bootstrap created a fresh session instead of reusing a live one.
    recreated: bool,
  },
  TcpPunchReady {
    ok: bool,
    err_msg: String,
    server_cand_byte_li: Vec<u8>,
  },
}

impl Encode for IpcResp {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    match self {
      Self::Pong { pid } => {
        w.u8(1)?;
        w.u32_be(*pid)
      }
      Self::SessionCreated {
        ok,
        err_msg,
        server_prof_byte_li,
        tcp_v4_port,
        tcp_v6_port,
        recreated,
      } => {
        w.u8(2)?;
        w.bool(*ok)?;
        err_msg.encode(w)?;
        encode_slice(w, server_prof_byte_li, MAX_PROF_BYTE_CNT)?;
        w.u16_be(*tcp_v4_port)?;
        w.u16_be(*tcp_v6_port)?;
        w.bool(*recreated)
      }
      Self::TcpPunchReady {
        ok,
        err_msg,
        server_cand_byte_li,
      } => {
        w.u8(3)?;
        w.bool(*ok)?;
        err_msg.encode(w)?;
        encode_slice(w, server_cand_byte_li, MAX_PROF_BYTE_CNT)
      }
    }
  }
}

impl<'de> Decode<'de> for IpcResp {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    match r.u8()? {
      1 => Ok(Self::Pong { pid: r.u32_be()? }),
      2 => Ok(Self::SessionCreated {
        ok: r.bool()?,
        err_msg: String::decode(r)?,
        server_prof_byte_li: decode_vec_bounded(r, MAX_PROF_BYTE_CNT)?,
        tcp_v4_port: r.u16_be()?,
        tcp_v6_port: r.u16_be()?,
        recreated: r.bool()?,
      }),
      3 => Ok(Self::TcpPunchReady {
        ok: r.bool()?,
        err_msg: String::decode(r)?,
        server_cand_byte_li: decode_vec_bounded(r, MAX_PROF_BYTE_CNT)?,
      }),
      _ => Err(CodecError::Enum),
    }
  }
}

/// Resolves the per-user Unix domain socket path for `bbb --daemon`.
#[must_use]
pub fn default_sock_path(override_opt: Option<&Path>) -> PathBuf {
  if let Some(p) = override_opt {
    return p.to_path_buf();
  }
  #[cfg(unix)]
  {
    // SAFETY: `geteuid()` is a pure process credential query.
    // SAFETY: `geteuid` takes no arguments and cannot fail; it only reads the
    // process credential.
    let uid = unsafe { libc::geteuid() };
    if let Some(xdg) = env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
      PathBuf::from(xdg).join(format!("bbb-p{DAEMON_PROTO_VER}-{uid}.sock"))
    } else {
      PathBuf::from(format!("/tmp/bbb-{uid}")).join(format!("daemon-p{DAEMON_PROTO_VER}.sock"))
    }
  }
  #[cfg(windows)]
  {
    let base = env::var_os("LOCALAPPDATA")
      .or_else(|| env::var_os("TEMP"))
      .map(PathBuf::from)
      .unwrap_or_else(|| PathBuf::from("."));
    base
      .join("bbb")
      .join(format!("daemon-p{DAEMON_PROTO_VER}.sock"))
  }
}

/// Derives the advisory flock file path matching `sock_path`.
#[must_use]
pub fn daemon_lock_path(sock_path: &Path) -> PathBuf {
  let mut os = sock_path.as_os_str().to_os_string();
  os.push(".lock");
  PathBuf::from(os)
}

/// Ensures parent directory of `sock_path` exists with strict permissions on Unix.
pub fn prepare_sock_dir(sock_path: &Path) -> Result<()> {
  if let Some(parent) = sock_path.parent()
    && !parent.as_os_str().is_empty()
  {
    secure_dir(parent)?;
  }
  Ok(())
}

/// Creates or verifies a private directory owned by this user.
///
/// A predictable `/tmp/bbb-<uid>` path can be pre-created by another local user
/// (or replaced with a symlink), so an existing directory is only trusted when
/// it is a real directory owned by us with no group or world permissions.
#[cfg(unix)]
fn secure_dir(path: &Path) -> Result<()> {
  use std::os::unix::fs::{MetadataExt, PermissionsExt};

  // SAFETY: `geteuid` takes no arguments and cannot fail; it only reads the
  // process credential.
  let uid = unsafe { libc::geteuid() };
  if !path.exists() {
    fs::create_dir_all(path)?;
  }
  // Resolve symlinks first: `/tmp` itself is a symlink on macOS, so only the
  // final target's owner and mode decide whether the directory is trusted.
  let real = fs::canonicalize(path)?;
  let md = fs::metadata(&real)?;
  if !md.is_dir() {
    return Err(Error::Ipc(format!(
      "socket directory {} is not a directory",
      real.display()
    )));
  }
  if md.uid() != uid {
    return Err(Error::Ipc(format!(
      "socket directory {} is owned by uid {}, expected {uid}",
      real.display(),
      md.uid()
    )));
  }
  if md.mode() & 0o077 != 0 {
    fs::set_permissions(&real, fs::Permissions::from_mode(0o700))?;
  }
  Ok(())
}

#[cfg(windows)]
fn secure_dir(path: &Path) -> Result<()> {
  fs::create_dir_all(path)?;
  Ok(())
}

fn spawn_detached_daemon(exe: &Path, sock_path: &Path, extra_arg_li: &[String]) -> Result<()> {
  let mut cmd = Command::new(exe);
  cmd
    .arg("--daemon")
    .arg("--sock")
    .arg(sock_path)
    .args(extra_arg_li)
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null());

  #[cfg(unix)]
  {
    use std::os::unix::process::CommandExt;
    // Detach into its own session so SSH exit closes cleanly without SIGHUP.
    // SAFETY: `setsid` is async-signal-safe before exec.
    unsafe {
      cmd.pre_exec(|| {
        if libc::setsid() < 0 {
          return Err(IoError::last_os_error());
        }
        Ok(())
      });
    }
  }
  #[cfg(windows)]
  {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
  }

  let _child = cmd.spawn()?;
  Ok(())
}

/// Connects to an existing per-user `bbb --daemon` or elects one leader via `File::try_lock()`
/// to spawn it detached, ensuring N concurrent logins produce at most 1 daemon.
pub async fn ensure_daemon_connected(
  sock_path: &Path,
  extra_arg_li: &[String],
) -> Result<UnixStream> {
  let exe = env::current_exe()?;
  ensure_daemon_connected_with_exe(&exe, sock_path, extra_arg_li).await
}

/// Variant taking an explicit executable path (useful when testing from an integration test harness).
pub async fn ensure_daemon_connected_with_exe(
  exe: &Path,
  sock_path: &Path,
  extra_arg_li: &[String],
) -> Result<UnixStream> {
  if let Ok(stream) = UnixStream::connect(current_net_core(), sock_path).await {
    return Ok(stream);
  }
  prepare_sock_dir(sock_path)?;
  let lock_path = daemon_lock_path(sock_path);
  let deadline = Instant::now() + DAEMON_READY_TIMEOUT;
  let mut lock_file: Option<File> = None;

  loop {
    if let Ok(stream) = UnixStream::connect(current_net_core(), sock_path).await {
      drop(lock_file);
      return Ok(stream);
    }
    if lock_file.is_none() {
      let f = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)?;
      if f.try_lock().is_ok() {
        if let Ok(stream) = UnixStream::connect(current_net_core(), sock_path).await {
          return Ok(stream);
        }
        let _ = fs::remove_file(sock_path);
        spawn_detached_daemon(exe, sock_path, extra_arg_li)?;
        lock_file = Some(f);
      }
    }
    if Instant::now() >= deadline {
      return Err(Error::Ipc(format!(
        "timed out waiting for daemon socket {}",
        sock_path.display()
      )));
    }
    sleep(Duration::from_millis(15)).await;
  }
}

/// Writes one `[u32_be len | payload]` IPC message onto `stream`.
pub async fn send_ipc<T: Encode>(stream: &mut UnixStream, msg: &T) -> Result<()> {
  let buf = encode_u32_framed(msg, 4096)?;
  if buf.len().saturating_sub(4) > MAX_IPC_FRAME_LEN {
    return Err(Error::Ipc("ipc message too large".into()));
  }
  let (res, _) = stream.write_all(buf).await;
  res?;
  Ok(())
}

/// Reads and decodes one length-prefixed IPC message from `stream`.
pub async fn recv_ipc<T: for<'de> Decode<'de>>(stream: &mut UnixStream) -> Result<T> {
  let (res, hdr) = stream.read_exact(vec![0u8; 4]).await;
  res?;
  let len = usize::try_from(u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]))
    .map_err(|_| Error::Ipc("ipc length overflow".into()))?;
  if len == 0 || len > MAX_IPC_FRAME_LEN {
    return Err(Error::Ipc("invalid ipc message length".into()));
  }
  let (res, body) = stream.read_exact(vec![0u8; len]).await;
  res?;
  let mut r = Reader::new(&body);
  let val = T::decode(&mut r)?;
  Ok(val)
}

/// Builds the `--daemon` extra arguments shared by bootstrap and restart paths.
#[must_use]
pub fn daemon_extra_arg_li(port_cnt: u16, daemon_idle_sec: u64) -> [String; 4] {
  [
    "--ports".to_string(),
    port_cnt.to_string(),
    "--daemon-idle".to_string(),
    daemon_idle_sec.to_string(),
  ]
}

/// Derives the advisory pid file path matching `sock_path`.
#[must_use]
pub fn daemon_pid_path(sock_path: &Path) -> PathBuf {
  let mut os = sock_path.as_os_str().to_os_string();
  os.push(".pid");
  PathBuf::from(os)
}

/// Records the daemon process id next to its socket so `bbb --restart` can find it later.
pub fn write_daemon_pid(sock_path: &Path) -> Result<()> {
  fs::write(daemon_pid_path(sock_path), process::id().to_string())?;
  Ok(())
}

/// Cheap liveness probe used to prune status files of processes that died without cleanup.
#[must_use]
pub fn pid_alive(pid: u32) -> bool {
  if pid == 0 {
    return false;
  }
  #[cfg(unix)]
  {
    // SAFETY: `kill` with signal 0 only performs an existence/permission check.
    let res = unsafe { libc::kill(pid as libc::pid_t, 0) };
    if res == 0 {
      return true;
    }
    // A live process owned by another user answers `EPERM` instead of `ESRCH`.
    IoError::last_os_error().raw_os_error() == Some(libc::EPERM)
  }
  #[cfg(windows)]
  {
    // Windows has no signal-0 equivalent without extra crates; rely on snapshot staleness.
    let _ = pid;
    true
  }
}

/// Reads the recorded daemon pid, if any.
#[must_use]
pub fn read_daemon_pid(sock_path: &Path) -> Option<u32> {
  let raw = fs::read_to_string(daemon_pid_path(sock_path)).ok()?;
  raw.trim().parse().ok()
}

/// Removes the socket and pid file of a daemon that is known to be gone.
pub fn purge_daemon_file(sock_path: &Path) {
  let _ = fs::remove_file(sock_path);
  let _ = fs::remove_file(daemon_pid_path(sock_path));
}

/// Outcome of probing the daemon UDS control socket.
pub(crate) enum PingProbe {
  /// A daemon answered with its pid.
  Alive(u32),
  /// Nothing accepts connections on the socket (missing or stale file).
  Unreachable,
  /// A listener accepted but did not answer in time, i.e. a wedged daemon keeps the socket.
  Unresponsive,
}

pub(crate) async fn probe_daemon(sock_path: &Path) -> PingProbe {
  let connect = UnixStream::connect(current_net_core(), sock_path);
  let Ok(Ok(mut stream)) = timeout(PING_TIMEOUT, connect).await else {
    return PingProbe::Unreachable;
  };
  if send_ipc(&mut stream, &IpcReq::Ping).await.is_err() {
    return PingProbe::Unresponsive;
  }
  match timeout(PING_TIMEOUT, recv_ipc::<IpcResp>(&mut stream)).await {
    Ok(Ok(IpcResp::Pong { pid })) => PingProbe::Alive(pid),
    _ => PingProbe::Unresponsive,
  }
}

/// Asks a live daemon for its pid over the UDS control socket.
pub async fn ping_daemon_pid(sock_path: &Path) -> Option<u32> {
  match probe_daemon(sock_path).await {
    PingProbe::Alive(pid) => Some(pid),
    PingProbe::Unreachable | PingProbe::Unresponsive => None,
  }
}

#[cfg(unix)]
fn daemon_alive(pid: u32) -> bool {
  // SAFETY: `kill(pid, 0)` only probes process existence and delivers no signal.
  unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

#[cfg(unix)]
fn daemon_signal(pid: u32, sig: libc::c_int) {
  // SAFETY: callers re-verify `pid_is_daemon` immediately before signalling this pid.
  unsafe {
    libc::kill(pid as libc::pid_t, sig);
  }
}

#[cfg(unix)]
fn daemon_terminate(pid: u32) {
  daemon_signal(pid, libc::SIGTERM);
}

#[cfg(unix)]
fn daemon_kill(pid: u32) {
  daemon_signal(pid, libc::SIGKILL);
}

#[cfg(windows)]
fn daemon_alive(pid: u32) -> bool {
  let want = pid.to_string();
  Command::new("tasklist")
    .args(["/FI", &format!("PID eq {want}"), "/FO", "CSV", "/NH"])
    .output()
    .is_ok_and(|out| {
      String::from_utf8_lossy(&out.stdout).lines().any(|line| {
        line
          .split(',')
          .nth(1)
          .is_some_and(|field| field.trim_matches('"') == want)
      })
    })
}

#[cfg(windows)]
fn daemon_terminate(pid: u32) {
  let _ = Command::new("taskkill")
    .args(["/PID", &pid.to_string()])
    .status();
}

#[cfg(windows)]
fn daemon_kill(pid: u32) {
  let _ = Command::new("taskkill")
    .args(["/F", "/PID", &pid.to_string()])
    .status();
}

/// True when a command line is a `bbb --daemon` bound to `sock`.
fn cmd_is_daemon(cmd: &str, sock: &str) -> bool {
  let mut is_daemon = false;
  let mut it = cmd.split_whitespace();
  while let Some(tok) = it.next() {
    if unquote(tok) == "--daemon" {
      is_daemon = true;
    } else if unquote(tok) == "--sock" {
      if it.next().map(unquote) != Some(sock) {
        return false;
      }
    } else if let Some(val) = unquote(tok).strip_prefix("--sock=")
      && val != sock
    {
      return false;
    }
  }
  is_daemon
}

/// Strips the quotes `shell_quote` adds around paths that contain spaces.
fn unquote(tok: &str) -> &str {
  tok.trim_matches('"').trim_matches('\'')
}

/// Reads the effective uid of `pid` without leaving the current thread blocked for long.
#[cfg(target_os = "linux")]
fn pid_uid(pid: u32) -> Option<u32> {
  let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
  let line = status.lines().find(|l| l.starts_with("Uid:"))?;
  line.split_whitespace().nth(2)?.parse().ok()
}

#[cfg(all(unix, not(target_os = "linux")))]
fn pid_uid(pid: u32) -> Option<u32> {
  let out = Command::new("ps")
    .args(["-p", &pid.to_string(), "-o", "uid="])
    .output()
    .ok()?;
  String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

/// Verifies a recorded pid still belongs to the daemon bound to `sock_path` before signalling it.
fn pid_is_daemon(pid: u32, sock_path: &Path) -> bool {
  let sock = sock_path.to_string_lossy();
  #[cfg(target_os = "linux")]
  {
    // SAFETY: `geteuid` takes no arguments and cannot fail.
    if pid_uid(pid) != Some(unsafe { libc::geteuid() }) {
      return false;
    }
    let Ok(raw) = fs::read(format!("/proc/{pid}/cmdline")) else {
      return false;
    };
    cmd_is_daemon(
      &String::from_utf8_lossy(&raw).replace('\0', " "),
      sock.as_ref(),
    )
  }
  #[cfg(all(unix, not(target_os = "linux")))]
  {
    // SAFETY: `geteuid` takes no arguments and cannot fail.
    if pid_uid(pid) != Some(unsafe { libc::geteuid() }) {
      return false;
    }
    let Ok(out) = Command::new("ps")
      .args(["-p", &pid.to_string(), "-o", "command="])
      .output()
    else {
      return false;
    };
    cmd_is_daemon(&String::from_utf8_lossy(&out.stdout), sock.as_ref())
  }
  #[cfg(windows)]
  {
    // No portable command-line probe without extra crates: only trust a pid answered by Pong.
    let _ = (pid, sock);
    false
  }
}

/// Locates a daemon by scanning process command lines, covering daemons started before pid files.
fn find_daemon_pid(sock_path: &Path) -> Option<u32> {
  #[cfg(unix)]
  {
    let out = Command::new("ps")
      .args(["-eo", "pid=,command="])
      .output()
      .ok()?;
    let sock = sock_path.to_string_lossy();
    String::from_utf8_lossy(&out.stdout)
      .lines()
      .find_map(|line| {
        let line = line.trim_start();
        let (pid_str, cmd) = line.split_once(' ')?;
        let pid: u32 = pid_str.parse().ok()?;
        if pid == process::id() || !cmd_is_daemon(cmd, sock.as_ref()) {
          return None;
        }
        Some(pid)
      })
  }
  #[cfg(windows)]
  {
    let _ = sock_path;
    None
  }
}

/// True when the process is gone, or no longer the daemon bound to `sock_path`.
fn daemon_gone(pid: u32, sock_path: &Path) -> bool {
  if !daemon_alive(pid) {
    return true;
  }
  #[cfg(unix)]
  {
    // A zombie keeps `kill(pid, 0)` succeeding but loses its cmdline.
    !pid_is_daemon(pid, sock_path)
  }
  #[cfg(windows)]
  {
    let _ = sock_path;
    false
  }
}

async fn daemon_wait_exit(pid: u32, sock_path: &Path, dur: Duration) -> bool {
  let deadline = Instant::now() + dur;
  let mut tick = 0u32;
  loop {
    if tick.is_multiple_of(IDENTITY_POLL_DIV) {
      if daemon_gone(pid, sock_path) {
        return true;
      }
    } else if !daemon_alive(pid) {
      return true;
    }
    tick = tick.wrapping_add(1);
    if Instant::now() >= deadline {
      return false;
    }
    sleep(EXIT_POLL).await;
  }
}

/// Stops the daemon that owns `sock_path`, escalating from the UDS ping to `SIGTERM`/`SIGKILL`.
///
/// Returns the stopped pid, or `None` when no daemon was running. Stale socket/pid files are
/// removed only when nothing owns the socket, so a wedged daemon is never orphaned silently.
pub async fn stop_daemon(sock_path: &Path) -> Result<Option<u32>> {
  let probe = probe_daemon(sock_path).await;
  let pid = match probe {
    PingProbe::Alive(pid) => Some(pid),
    PingProbe::Unreachable | PingProbe::Unresponsive => read_daemon_pid(sock_path)
      .filter(|&pid| pid_is_daemon(pid, sock_path))
      .or_else(|| find_daemon_pid(sock_path)),
  };
  let Some(pid) = pid.filter(|&pid| daemon_alive(pid)) else {
    if matches!(probe, PingProbe::Unresponsive) {
      return Err(Error::Ipc(format!(
        "daemon on {} accepts connections but does not answer ping; kill it manually",
        sock_path.display()
      )));
    }
    purge_daemon_file(sock_path);
    return Ok(None);
  };
  daemon_terminate(pid);
  if !daemon_wait_exit(pid, sock_path, TERM_GRACE).await {
    if !daemon_alive(pid) {
      purge_daemon_file(sock_path);
      return Ok(Some(pid));
    }
    daemon_kill(pid);
    if !daemon_wait_exit(pid, sock_path, KILL_GRACE).await {
      return Err(Error::Ipc(format!(
        "daemon {pid} did not exit after SIGKILL"
      )));
    }
  }
  // A hard-killed daemon cannot unlink its socket; a concurrently spawned one keeps it.
  if !matches!(probe_daemon(sock_path).await, PingProbe::Alive(_)) {
    purge_daemon_file(sock_path);
  }
  Ok(Some(pid))
}

/// Starts (or attaches to) the per-user daemon and returns its pid.
pub async fn ensure_daemon_pid(sock_path: &Path, extra_arg_li: &[String]) -> Result<u32> {
  let mut stream = ensure_daemon_connected(sock_path, extra_arg_li).await?;
  send_ipc(&mut stream, &IpcReq::Ping).await?;
  match recv_ipc::<IpcResp>(&mut stream).await? {
    IpcResp::Pong { pid } => Ok(pid),
    other => Err(Error::Ipc(format!(
      "unexpected IPC response while reading daemon pid: {other:?}"
    ))),
  }
}
