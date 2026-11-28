#[cfg(not(unix))]
use std::io;
#[cfg(unix)]
use std::os::fd::RawFd;
use std::{
  cell::RefCell,
  io::{self as std_io, Error as IoError, ErrorKind, Read, Write},
  mem::MaybeUninit,
  net::IpAddr,
  thread::{self, JoinHandle},
};

#[cfg(unix)]
use libc::{
  EAGAIN, EINTR, EINVAL, EPERM, EWOULDBLOCK, S_IFMT, S_IFREG, STDIN_FILENO, STDOUT_FILENO, c_void,
  fstat, read, stat, write,
};
use mpath_codec::{decode_exact, encode_u32_framed};
use mpath_ctl::{ControlChannel, ControlMsg, MAX_MSG_PAYLOAD, PeerEndpoint};
#[cfg(not(unix))]
use qio::spawn_blocking;
#[cfg(unix)]
use qio::{
  Either, select, spawn_blocking,
  sync::AbortSource,
  watch::{RawPollKind, wait_raw_fd},
};
use qio::{
  chan::{AsyncRx, MAsyncTx, mpsc},
  sync::Mutex,
  time::timeout,
};

use crate::{
  Error, Result,
  auth::DEFAULT_HANDSHAKE_TIMEOUT,
  client::{SshExecChannel, SshExecReader, SshExecWriter},
  error::to_ctl_err,
};

/// Magic prelude emitted on remote stdout once `msync --server` enters stdio control mode.
pub const CTL_PRELUDE: &[u8] = b"MPCTL1\n";

const MAX_PRELUDE_GARBAGE: usize = 4096;
const CTL_SCRATCH_CAP: usize = MAX_MSG_PAYLOAD + 64;
#[cfg(unix)]
const UNIX_READ_CHUNK: usize = 8192;
#[cfg(unix)]
const UNIX_PIPE_WRITE_CHUNK: usize = 4096;

fn encode_ctl_frame(msg: &ControlMsg) -> mpath_ctl::Result<Vec<u8>> {
  let init = (msg.payload.len() + 32).clamp(64, CTL_SCRATCH_CAP);
  encode_u32_framed(msg, init).map_err(|e| to_ctl_err(Error::from(e)))
}

/// POSIX single-quote escaper safe for non-interactive `exec` commands.
#[must_use]
pub fn shell_quote(raw: &str) -> String {
  let mut out = String::with_capacity(raw.len() + 2);
  out.push('\'');
  for ch in raw.chars() {
    if ch == '\'' {
      out.push_str("'\"'\"'");
    } else {
      out.push(ch);
    }
  }
  out.push('\'');
  out
}

struct SshCtlRx {
  reader: SshExecReader,
  stash: Vec<u8>,
}

/// Framed [`ControlChannel`] multiplexed inside an SSHv2 `"exec"` stream (`MPCTL1\n` + `[u32_be len | ControlMsg]`).
pub struct SshControlChannel {
  rx: Mutex<SshCtlRx>,
  tx: Mutex<SshExecWriter>,
  remote: PeerEndpoint,
  remote_ip: IpAddr,
}

impl SshControlChannel {
  /// Wraps an open [`SshExecChannel`] targeting `remote_ip` and waits for the `MPCTL1\n` prelude.
  pub async fn handshake(
    chan: SshExecChannel,
    remote: PeerEndpoint,
    cmd_name: String,
  ) -> Result<Self> {
    let remote_ip = chan.remote_ip();
    let (reader, writer) = chan.split();
    let mut ctl_rx = SshCtlRx {
      reader,
      stash: Vec::with_capacity(4096),
    };
    timeout(
      DEFAULT_HANDSHAKE_TIMEOUT,
      await_prelude(&mut ctl_rx, &cmd_name),
    )
    .await
    .map_err(|_| Error::Timeout)??;
    Ok(Self {
      rx: Mutex::new(ctl_rx),
      tx: Mutex::new(writer),
      remote,
      remote_ip,
    })
  }

  /// Resolved IP address of the connected SSH server (for direct/punched UDP/TCP endpoints).
  #[must_use]
  pub const fn remote_ip(&self) -> IpAddr {
    self.remote_ip
  }

  /// Returns captured remote stderr lines for diagnostics.
  pub async fn stderr_snapshot(&self) -> String {
    let guard = self.tx.lock().await;
    guard.stderr()
  }
}

async fn await_prelude(ctl_rx: &mut SshCtlRx, cmd_name: &str) -> Result<()> {
  loop {
    if let Some(pos) = ctl_rx
      .stash
      .windows(CTL_PRELUDE.len())
      .position(|w| w == CTL_PRELUDE)
    {
      ctl_rx.stash.drain(..pos + CTL_PRELUDE.len());
      return Ok(());
    }
    if ctl_rx.stash.len() > MAX_PRELUDE_GARBAGE {
      return Err(Error::Protocol(
        "remote stdout exceeded prelude scan cap without MPCTL1 header".into(),
      ));
    }
    match ctl_rx.reader.read_stdout_chunk().await? {
      Some(chunk) => ctl_rx.stash.extend_from_slice(&chunk),
      None => {
        let exit = ctl_rx.reader.finish_exit_status().await;
        let stderr = ctl_rx.reader.stderr().trim().to_string();
        if exit == Some(127) || stderr.contains("not found") || stderr.contains("No such file") {
          return Err(Error::RemoteCommandNotFound {
            cmd: cmd_name.to_owned(),
            stderr,
          });
        }
        if let Some(code) = exit {
          return Err(Error::RemoteExit { code, stderr });
        }
        return Err(Error::Closed);
      }
    }
  }
}

fn decode_ctl_frame(stash: &mut Vec<u8>) -> Result<Option<ControlMsg>> {
  if stash.len() < 4 {
    return Ok(None);
  }
  let len = usize::try_from(u32::from_be_bytes([stash[0], stash[1], stash[2], stash[3]]))
    .map_err(|_| Error::Protocol("control frame length overflow".into()))?;
  if len == 0 || len > CTL_SCRATCH_CAP {
    return Err(Error::Protocol(format!(
      "invalid control frame size: {len}"
    )));
  }
  let total = 4 + len;
  if stash.len() < total {
    return Ok(None);
  }
  let msg = decode_exact(&stash[4..total]).map_err(Error::from)?;
  stash.drain(..total);
  Ok(Some(msg))
}

async fn ensure_stdout_bytes(ctl_rx: &mut SshCtlRx, want: usize) -> Result<()> {
  while ctl_rx.stash.len() < want {
    match ctl_rx.reader.read_stdout_chunk().await? {
      Some(data) => ctl_rx.stash.extend_from_slice(&data),
      None => return Err(Error::Closed),
    }
  }
  Ok(())
}

impl ControlChannel for SshControlChannel {
  fn remote_endpoint(&self) -> &PeerEndpoint {
    &self.remote
  }

  async fn send(&self, msg: &ControlMsg) -> mpath_ctl::Result<()> {
    let framed = encode_ctl_frame(msg)?;
    let mut guard = self.tx.lock().await;
    guard.write_stdin(&framed).await.map_err(to_ctl_err)
  }

  async fn recv(&self) -> mpath_ctl::Result<ControlMsg> {
    let mut ctl_rx = self.rx.lock().await;
    ensure_stdout_bytes(&mut ctl_rx, 4)
      .await
      .map_err(to_ctl_err)?;
    let len = usize::try_from(u32::from_be_bytes([
      ctl_rx.stash[0],
      ctl_rx.stash[1],
      ctl_rx.stash[2],
      ctl_rx.stash[3],
    ]))
    .map_err(|_| to_ctl_err(Error::Protocol("control frame length overflow".into())))?;
    if len == 0 || len > CTL_SCRATCH_CAP {
      return Err(to_ctl_err(Error::Protocol(format!(
        "invalid control frame size: {len}"
      ))));
    }
    let total = 4 + len;
    ensure_stdout_bytes(&mut ctl_rx, total)
      .await
      .map_err(to_ctl_err)?;
    decode_ctl_frame(&mut ctl_rx.stash)
      .map_err(to_ctl_err)?
      .ok_or_else(|| to_ctl_err(Error::Closed))
  }

  async fn close(&self) -> mpath_ctl::Result<()> {
    let mut guard = self.tx.lock().await;
    let _ = guard.send_eof().await;
    guard.close().await.map_err(to_ctl_err)
  }
}

#[cfg(unix)]
struct UnixStdioRx {
  stash: Vec<u8>,
  pollable: Option<bool>,
}

#[cfg(unix)]
struct UnixStdioTx {
  pollable: Option<bool>,
}

#[cfg(unix)]
fn fd_is_regular(fd: RawFd) -> bool {
  let mut st = MaybeUninit::<stat>::uninit();
  // SAFETY: `fstat` writes to valid aligned stack storage when returning 0.
  let rc = unsafe { fstat(fd, st.as_mut_ptr()) };
  if rc != 0 {
    return false;
  }
  // SAFETY: `fstat` succeeded, so `st` is initialized.
  let st = unsafe { st.assume_init() };
  (st.st_mode & S_IFMT) == S_IFREG
}

#[cfg(unix)]
use qio::IoError as QioIoError;

#[cfg(unix)]
fn is_unpollable_err(err: &QioIoError) -> bool {
  matches!(err.raw_os_error(), Some(code) if code == EPERM || code == EINVAL)
}

#[cfg(unix)]
fn blocking_fd_read(fd: RawFd, max_len: usize) -> std_io::Result<Vec<u8>> {
  let mut buf = vec![0u8; max_len];
  loop {
    // SAFETY: `buf` is a live writable allocation of `buf.len()` bytes.
    let rc = unsafe { read(fd, buf.as_mut_ptr().cast::<c_void>(), buf.len()) };
    if rc < 0 {
      let err = IoError::last_os_error();
      if err.raw_os_error() == Some(EINTR) {
        continue;
      }
      return Err(err);
    }
    buf.truncate(rc as usize);
    return Ok(buf);
  }
}

#[cfg(unix)]
fn blocking_fd_write_all(fd: RawFd, data: &[u8]) -> Result<()> {
  let mut off = 0usize;
  while off < data.len() {
    // SAFETY: `data[off..]` points to initialized readable bytes within slice bounds.
    let rc = unsafe { write(fd, data[off..].as_ptr().cast::<c_void>(), data.len() - off) };
    if rc < 0 {
      let err = IoError::last_os_error();
      if err.raw_os_error() == Some(EINTR) {
        continue;
      }
      return Err(Error::Io(err));
    }
    if rc == 0 {
      return Err(Error::Closed);
    }
    off += rc as usize;
  }
  Ok(())
}

#[cfg(unix)]
impl UnixStdioRx {
  async fn read_more(&mut self, close: &AbortSource) -> Result<()> {
    if close.is_aborted() {
      return Err(Error::Closed);
    }
    let pollable = *self
      .pollable
      .get_or_insert_with(|| !fd_is_regular(STDIN_FILENO));
    if pollable {
      loop {
        match select(
          close.aborted(),
          wait_raw_fd(STDIN_FILENO, RawPollKind::Read),
        )
        .await
        {
          Either::Left(()) => return Err(Error::Closed),
          Either::Right(Ok(ready)) => {
            if !ready.readable && !ready.hup && !ready.err {
              continue;
            }
            let mut buf = [0u8; UNIX_READ_CHUNK];
            let rc = loop {
              // SAFETY: `wait_raw_fd` reported readiness on `STDIN_FILENO`; `buf` is valid for `buf.len()` bytes.
              let n = unsafe { read(STDIN_FILENO, buf.as_mut_ptr().cast::<c_void>(), buf.len()) };
              if n < 0 {
                let code = IoError::last_os_error().raw_os_error().unwrap_or(0);
                if code == EINTR {
                  continue;
                }
                if code == EAGAIN || code == EWOULDBLOCK {
                  break isize::MIN;
                }
                return Err(Error::Io(IoError::last_os_error()));
              }
              break n;
            };
            if rc == isize::MIN {
              continue;
            }
            if rc == 0 {
              return Err(Error::Closed);
            }
            self.stash.extend_from_slice(&buf[..rc as usize]);
            return Ok(());
          }
          Either::Right(Err(err)) if is_unpollable_err(&err) => {
            self.pollable = Some(false);
            break;
          }
          Either::Right(Err(err)) => return Err(Error::Io(err.into())),
        }
      }
    }

    let chunk = match select(
      close.aborted(),
      spawn_blocking(move || blocking_fd_read(STDIN_FILENO, UNIX_READ_CHUNK)),
    )
    .await
    {
      Either::Left(()) => return Err(Error::Closed),
      Either::Right(res) => res??,
    };
    if chunk.is_empty() {
      return Err(Error::Closed);
    }
    self.stash.extend_from_slice(&chunk);
    Ok(())
  }
}

#[cfg(unix)]
impl UnixStdioTx {
  async fn write_all(&mut self, close: &AbortSource, data: Vec<u8>) -> Result<()> {
    if close.is_aborted() {
      return Err(Error::Closed);
    }
    let mut off = 0usize;
    let pollable = *self
      .pollable
      .get_or_insert_with(|| !fd_is_regular(STDOUT_FILENO));
    if pollable {
      while off < data.len() {
        match select(
          close.aborted(),
          wait_raw_fd(STDOUT_FILENO, RawPollKind::Write),
        )
        .await
        {
          Either::Left(()) => return Err(Error::Closed),
          Either::Right(Ok(ready)) => {
            if ready.err && !ready.writable {
              return Err(Error::Closed);
            }
            if !ready.writable {
              continue;
            }
            let chunk = &data[off..(off + UNIX_PIPE_WRITE_CHUNK).min(data.len())];
            // SAFETY: `wait_raw_fd` reported writable readiness on `STDOUT_FILENO`; chunk slice is valid.
            let rc = unsafe { write(STDOUT_FILENO, chunk.as_ptr().cast::<c_void>(), chunk.len()) };
            if rc < 0 {
              let err = IoError::last_os_error();
              let code = err.raw_os_error().unwrap_or(0);
              if code == EINTR || code == EAGAIN || code == EWOULDBLOCK {
                continue;
              }
              return Err(Error::Io(err));
            }
            if rc == 0 {
              return Err(Error::Closed);
            }
            off += rc as usize;
          }
          Either::Right(Err(err)) if is_unpollable_err(&err) => {
            self.pollable = Some(false);
            break;
          }
          Either::Right(Err(err)) => return Err(Error::Io(err.into())),
        }
      }
      if off >= data.len() {
        return Ok(());
      }
    }

    match select(
      close.aborted(),
      spawn_blocking(move || blocking_fd_write_all(STDOUT_FILENO, &data[off..])),
    )
    .await
    {
      Either::Left(()) => Err(Error::Closed),
      Either::Right(res) => res?,
    }
  }
}

type PipeTxSender = MAsyncTx<mpsc::Ring<Option<Vec<u8>>>>;

enum StdioBackend {
  #[cfg(unix)]
  AsyncUnix {
    close: AbortSource,
    rx: Mutex<UnixStdioRx>,
    tx: Mutex<UnixStdioTx>,
  },
  Pipes {
    rx: Mutex<AsyncRx<mpsc::Ring<Result<ControlMsg>>>>,
    tx: RefCell<Option<PipeTxSender>>,
    tx_thread: RefCell<Option<JoinHandle<()>>>,
  },
}

/// Server-side [`ControlChannel`] speaking `MPCTL1\n` + length-prefixed [`ControlMsg`]
/// over OS `stdin`/`stdout` (zero-thread `qio::watch` on Unix) or custom blocking pipe streams.
pub struct StdioControlChannel {
  remote: PeerEndpoint,
  backend: StdioBackend,
}

impl Drop for StdioControlChannel {
  fn drop(&mut self) {
    match &mut self.backend {
      #[cfg(unix)]
      StdioBackend::AsyncUnix { close, .. } => close.abort(),
      StdioBackend::Pipes { tx, tx_thread, .. } => {
        // Drop the sender so the blocking `recv()` wakes with `Closed`
        // instead of parking forever.
        drop(tx.borrow_mut().take());
        // Never join: the caller-supplied writer may be stuck inside
        // `Write::write_all`. Once it returns, the next `recv()` sees the
        // closed channel and the thread exits on its own; dropping the handle
        // only detaches it, so `drop` stays non-blocking.
        drop(tx_thread.borrow_mut().take());
      }
    }
  }
}

impl StdioControlChannel {
  /// Emits `MPCTL1\n` on stdout immediately and initializes the stdio control channel.
  pub fn stdio(remote: PeerEndpoint) -> Result<Self> {
    #[cfg(unix)]
    {
      let mut out = std_io::stdout();
      out.write_all(CTL_PRELUDE)?;
      out.flush()?;
      Ok(Self {
        remote,
        backend: StdioBackend::AsyncUnix {
          close: AbortSource::new(),
          rx: Mutex::new(UnixStdioRx {
            stash: Vec::with_capacity(4096),
            pollable: None,
          }),
          tx: Mutex::new(UnixStdioTx { pollable: None }),
        },
      })
    }
    #[cfg(not(unix))]
    {
      Self::from_pipes(remote, Box::new(io::stdin()), Box::new(io::stdout()))
    }
  }

  /// Creates a stdio control channel over caller-provided blocking read/write streams.
  pub fn from_pipes<R, W>(remote: PeerEndpoint, reader: R, mut writer: W) -> Result<Self>
  where
    R: Read + Send + 'static,
    W: Write + Send + 'static,
  {
    writer.write_all(CTL_PRELUDE)?;
    writer.flush()?;

    let (in_tx, in_rx) = mpsc::bounded_block_async::<Result<ControlMsg>>(64);
    thread::Builder::new()
      .name("mpath-ssh-stdio-rx".into())
      .spawn(move || {
        let mut rd = reader;
        loop {
          let mut len_buf = [0u8; 4];
          if let Err(err) = rd.read_exact(&mut len_buf) {
            let mapped = if err.kind() == ErrorKind::UnexpectedEof {
              Error::Closed
            } else {
              Error::Io(err)
            };
            let _ = in_tx.send(Err(mapped));
            break;
          }
          let len = usize::try_from(u32::from_be_bytes(len_buf)).unwrap_or(0);
          if len == 0 || len > CTL_SCRATCH_CAP {
            let _ = in_tx.send(Err(Error::Protocol(format!(
              "invalid stdio control frame len: {len}"
            ))));
            break;
          }
          let mut body = vec![0u8; len];
          if let Err(err) = rd.read_exact(&mut body) {
            let mapped = if err.kind() == ErrorKind::UnexpectedEof {
              Error::Closed
            } else {
              Error::Io(err)
            };
            let _ = in_tx.send(Err(mapped));
            break;
          }
          let parsed = decode_exact(&body).map_err(Error::from);
          let stop = parsed.is_err();
          if in_tx.send(parsed).is_err() || stop {
            break;
          }
        }
      })?;

    let (out_tx, out_rx) = mpsc::bounded_async_block::<Option<Vec<u8>>>(64);
    let tx_thread = thread::Builder::new()
      .name("mpath-ssh-stdio-tx".into())
      .spawn(move || {
        let mut wr = writer;
        while let Ok(Some(frame)) = out_rx.recv() {
          if wr.write_all(&frame).is_err() || wr.flush().is_err() {
            break;
          }
        }
      })?;

    Ok(Self {
      remote,
      backend: StdioBackend::Pipes {
        rx: Mutex::new(in_rx),
        tx: RefCell::new(Some(out_tx)),
        tx_thread: RefCell::new(Some(tx_thread)),
      },
    })
  }
}

impl ControlChannel for StdioControlChannel {
  fn remote_endpoint(&self) -> &PeerEndpoint {
    &self.remote
  }

  async fn send(&self, msg: &ControlMsg) -> mpath_ctl::Result<()> {
    let framed = encode_ctl_frame(msg)?;
    match &self.backend {
      #[cfg(unix)]
      StdioBackend::AsyncUnix { close, tx, .. } => {
        let mut guard = tx.lock().await;
        guard.write_all(close, framed).await.map_err(to_ctl_err)
      }
      StdioBackend::Pipes { tx, .. } => {
        let sender = tx
          .borrow()
          .clone()
          .ok_or_else(|| to_ctl_err(Error::Closed))?;
        sender
          .send(Some(framed))
          .await
          .map_err(|_| to_ctl_err(Error::Closed))
      }
    }
  }

  async fn recv(&self) -> mpath_ctl::Result<ControlMsg> {
    match &self.backend {
      #[cfg(unix)]
      StdioBackend::AsyncUnix { close, rx, .. } => {
        let mut guard = rx.lock().await;
        loop {
          if let Some(msg) = decode_ctl_frame(&mut guard.stash).map_err(to_ctl_err)? {
            return Ok(msg);
          }
          guard.read_more(close).await.map_err(to_ctl_err)?;
        }
      }
      StdioBackend::Pipes { rx, .. } => {
        let guard = rx.lock().await;
        let res = guard.recv().await.map_err(|_| to_ctl_err(Error::Closed))?;
        res.map_err(to_ctl_err)
      }
    }
  }

  async fn close(&self) -> mpath_ctl::Result<()> {
    match &self.backend {
      #[cfg(unix)]
      StdioBackend::AsyncUnix { close, .. } => {
        close.abort();
        Ok(())
      }
      StdioBackend::Pipes { tx, tx_thread, .. } => {
        let sender_opt = tx.borrow_mut().take();
        if let Some(sender) = sender_opt {
          // Best-effort wake marker. A full queue means the writer is already
          // draining frames; once it observes the dropped sender it exits.
          let _ = sender.try_send(None);
        }
        // Never join: the caller-supplied writer may be parked inside
        // `Write::write_all` indefinitely (e.g. a full OS pipe). Detaching the
        // handle keeps `close` non-blocking; the thread exits on its own once
        // the write returns and the closed channel ends its `recv` loop.
        drop(tx_thread.borrow_mut().take());
        Ok(())
      }
    }
  }
}
