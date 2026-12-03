//! Local per-user daemon IPC: wire types, socket paths and process lifecycle.

mod proc;
mod secure;
mod wire;

#[cfg(unix)]
use std::io::Error as IoError;
use std::{
  env,
  fs::{self, File, OpenOptions},
  path::{Path, PathBuf},
  process::{self, Command, Stdio},
  time::{Duration, Instant},
};

use hio::{
  buf::{ReadRentExt, WriteRentExt},
  net::current_net_core,
  time::{sleep, timeout},
  uds::UnixStream,
};
use mpath_codec::{Decode, Encode, Reader, encode_u32_framed};
pub use mpath_link::{decode_opt_ip, encode_opt_ip};
pub use proc::{ensure_daemon_pid, pid_alive, stop_daemon};
pub use wire::{IpcReq, IpcResp, SessionInfo, SessionMode};
pub(crate) use wire::{MAX_SESSION_CNT, MODE_TAG_EXEC, MODE_TAG_PTY};

use crate::{Error, Result};

const MAX_IPC_FRAME_LEN: usize = 1024 * 1024;
/// Budget for one UDS connect + ping round trip.
const PING_TIMEOUT: Duration = Duration::from_millis(500);
const DAEMON_READY_TIMEOUT: Duration = Duration::from_secs(8);
/// Bumped whenever the IPC wire layout or the socket path scheme changes.
const DAEMON_PROTO_VER: u16 = 3;

/// Resolves the per-user Unix domain socket path for `bbb --daemon`.
#[must_use]
pub fn default_sock_path(override_opt: Option<&Path>) -> PathBuf {
  if let Some(p) = override_opt {
    return p.to_path_buf();
  }
  #[cfg(unix)]
  {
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
    secure::secure_dir(parent)?;
  }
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
#[doc(hidden)]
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

/// Identity of a bound socket file, so a late exit cannot unlink a replacement daemon's socket.
#[cfg(unix)]
#[must_use]
pub fn sock_file_id(path: &Path) -> Option<(u64, u64)> {
  use std::os::unix::fs::MetadataExt;

  let md = fs::symlink_metadata(path).ok()?;
  Some((md.dev(), md.ino()))
}

/// Windows has no inode to compare, so the socket is always treated as ours.
#[cfg(not(unix))]
#[must_use]
pub fn sock_file_id(_path: &Path) -> Option<(u64, u64)> {
  None
}

/// Removes the socket and pid file only while the socket is still the one this daemon bound.
///
/// The `.lock` is only held while electing a leader, so a daemon that exits late must not unlink
/// the socket a replacement already bound.
pub fn remove_bound_socket(sock_path: &Path, bound: Option<(u64, u64)>) {
  // Only skip when a replacement socket now occupies the path; a missing file still needs the
  // stale pid file cleaned up.
  if let (Some(id), Some(cur)) = (bound, sock_file_id(sock_path))
    && cur != id
  {
    return;
  }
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
