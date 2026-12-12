#[cfg(not(unix))]
use std::io;
#[cfg(unix)]
use std::os::fd::RawFd;
use std::{
  cell::RefCell,
  io::{ErrorKind, Read, Write},
  thread::{self, JoinHandle},
};
#[cfg(unix)]
use std::{
  io::{self as std_io, Error as IoError},
  mem::MaybeUninit,
};

#[cfg(unix)]
use hio::{
  Either, select, spawn_blocking,
  sync::AbortSource,
  watch::{RawPollKind, wait_raw_fd},
};
use hio::{
  chan::{AsyncRx, MAsyncTx, mpsc},
  sync::Mutex,
};
#[cfg(unix)]
use libc::{
  EAGAIN, EINTR, EINVAL, EPERM, EWOULDBLOCK, S_IFMT, S_IFREG, STDIN_FILENO, STDOUT_FILENO, c_void,
  fstat, read, stat, write,
};
use mpath_codec::decode_exact;
use mpath_ctl::{ControlChannel, ControlMsg, PeerEndpoint};

#[cfg(unix)]
use super::decode_ctl_frame;
use super::{CTL_PRELUDE, CTL_SCRATCH_CAP, encode_ctl_frame};
use crate::{Error, Result, error::to_ctl_err};

#[cfg(unix)]
const UNIX_READ_CHUNK: usize = 8192;
#[cfg(unix)]
const UNIX_PIPE_WRITE_CHUNK: usize = 4096;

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
use hio::IoError as HioIoError;

#[cfg(unix)]
fn is_unpollable_err(err: &HioIoError) -> bool {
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
  Pipe {
    rx: Mutex<AsyncRx<mpsc::Ring<Result<ControlMsg>>>>,
    tx: RefCell<Option<PipeTxSender>>,
    tx_thread: RefCell<Option<JoinHandle<()>>>,
  },
}

fn shutdown_pipe_tx(
  tx: &RefCell<Option<PipeTxSender>>,
  tx_thread: &RefCell<Option<JoinHandle<()>>>,
) {
  if let Some(sender) = tx.borrow_mut().take() {
    // Best-effort wake marker; if full, the writer exits once it observes the closed channel.
    let _ = sender.try_send(None);
  }
  // Never join: the caller-supplied writer may be parked inside `Write::write_all` indefinitely.
  // Detaching keeps `close`/`drop` non-blocking while the thread exits once `write_all` returns.
  drop(tx_thread.borrow_mut().take());
}

/// Server-side [`ControlChannel`] speaking `MPCTL1\n` + length-prefixed [`ControlMsg`]
/// over OS `stdin`/`stdout` (zero-thread `hio::watch` on Unix) or custom blocking pipe streams.
pub struct StdioControlChannel {
  remote: PeerEndpoint,
  backend: StdioBackend,
}

impl Drop for StdioControlChannel {
  fn drop(&mut self) {
    match &mut self.backend {
      #[cfg(unix)]
      StdioBackend::AsyncUnix { close, .. } => close.abort(),
      StdioBackend::Pipe { tx, tx_thread, .. } => shutdown_pipe_tx(tx, tx_thread),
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
      backend: StdioBackend::Pipe {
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
      StdioBackend::Pipe { tx, .. } => {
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
      StdioBackend::Pipe { rx, .. } => {
        let mut guard = rx.lock().await;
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
      StdioBackend::Pipe { tx, tx_thread, .. } => {
        shutdown_pipe_tx(tx, tx_thread);
        Ok(())
      }
    }
  }
}
