#[cfg(unix)]
use std::io::Error as IoError;
use std::{
  env,
  fs::{self, File, OpenOptions},
  net::{IpAddr, Ipv4Addr, Ipv6Addr},
  path::{Path, PathBuf},
  process::{Command, Stdio},
  time::{Duration, Instant},
};

use mpath_codec::{
  Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer, decode_vec_bounded,
  encode_slice,
};
use qio::{
  buf::{ReadRentExt, WriteRentExt},
  net::current_net_core,
  time::sleep,
  uds::UnixStream,
};

use crate::{Error, Result};

const MAX_CMD_ARG_CNT: usize = 256;
const MAX_PROF_BYTE_CNT: usize = 64 * 1024;
const MAX_IPC_FRAME_LEN: usize = 1024 * 1024;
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
      } => {
        w.u8(2)?;
        w.buf(uuid)?;
        mode.encode(w)?;
        w.u64_be(*idle_timeout_sec)?;
        encode_opt_ip(*peer_visible_ip, w)?;
        encode_slice(w, client_prof_byte_li, MAX_PROF_BYTE_CNT)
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
        Ok(Self::CreateSession {
          uuid,
          mode,
          idle_timeout_sec,
          peer_visible_ip,
          client_prof_byte_li,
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
      } => {
        w.u8(2)?;
        w.bool(*ok)?;
        err_msg.encode(w)?;
        encode_slice(w, server_prof_byte_li, MAX_PROF_BYTE_CNT)?;
        w.u16_be(*tcp_v4_port)?;
        w.u16_be(*tcp_v6_port)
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
    fs::create_dir_all(parent)?;
    #[cfg(unix)]
    {
      use std::os::unix::fs::PermissionsExt;
      let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
    }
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
  let mut buf = vec![0u8; 4096];
  let len = loop {
    let mut w = Writer::new(&mut buf[4..]);
    match msg.encode(&mut w) {
      Ok(()) => break w.position(),
      Err(CodecError::BufferFull) => {
        if buf.len() >= MAX_IPC_FRAME_LEN {
          return Err(Error::Ipc("ipc message too large".into()));
        }
        buf.resize((buf.len() * 2).min(MAX_IPC_FRAME_LEN + 4), 0);
      }
      Err(e) => return Err(e.into()),
    }
  };
  let u32_len = u32::try_from(len).map_err(|_| Error::Ipc("ipc len overflow".into()))?;
  buf[..4].copy_from_slice(&u32_len.to_be_bytes());
  buf.truncate(4 + len);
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
