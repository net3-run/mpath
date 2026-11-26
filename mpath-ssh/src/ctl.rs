use std::{
  io::{self, Read, Write},
  net::IpAddr,
  thread,
};

use mpath_codec::{decode_exact, encode_u32_framed};
use mpath_ctl::{
  ControlBootstrap, ControlChannel, ControlMsg, Error as MpathCtlError, MAX_MSG_PAYLOAD,
  PeerEndpoint,
};
use qio::{
  chan::{AsyncRx, MAsyncTx, mpsc},
  sync::Mutex,
};

use crate::{
  Error, Result,
  auth::SshAuthConfig,
  client::{SshClient, SshExecChannel, SshExecReader, SshExecWriter},
  config::SshTarget,
  error::to_ctl_err,
};

/// Magic prelude emitted on remote stdout once `msync --server` enters stdio control mode.
pub const CTL_PRELUDE: &[u8] = b"MPCTL1\n";

const MAX_PRELUDE_GARBAGE: usize = 4096;
const CTL_SCRATCH_CAP: usize = MAX_MSG_PAYLOAD + 64;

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
    await_prelude(&mut ctl_rx, &cmd_name).await?;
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
    let res = decode_exact(&ctl_rx.stash[4..total]).map_err(|e| to_ctl_err(Error::from(e)));
    ctl_rx.stash.drain(..total);
    res
  }

  async fn close(&self) -> mpath_ctl::Result<()> {
    let mut guard = self.tx.lock().await;
    let _ = guard.send_eof().await;
    guard.close().await.map_err(to_ctl_err)
  }
}

/// [`ControlBootstrap`] spawning a remote `exec` command over pure-Rust `qio` SSH.
pub struct SshControlBootstrap {
  pub target: SshTarget,
  pub auth: SshAuthConfig,
  pub remote_bin: String,
  pub remote_cmd: String,
}

impl SshControlBootstrap {
  #[must_use]
  pub fn new(
    target: SshTarget,
    auth: SshAuthConfig,
    remote_bin: String,
    remote_cmd: String,
  ) -> Self {
    Self {
      target,
      auth,
      remote_bin,
      remote_cmd,
    }
  }
}

impl ControlBootstrap for SshControlBootstrap {
  type Channel = SshControlChannel;

  async fn connect(&self, peer: &PeerEndpoint) -> mpath_ctl::Result<Self::Channel> {
    let client = SshClient::connect(&self.target, &self.auth)
      .await
      .map_err(to_ctl_err)?;
    let chan = client.exec(&self.remote_cmd).await.map_err(to_ctl_err)?;
    SshControlChannel::handshake(chan, peer.clone(), self.remote_bin.clone())
      .await
      .map_err(to_ctl_err)
  }

  async fn accept(&self) -> mpath_ctl::Result<Self::Channel> {
    Err(MpathCtlError::Io(io::Error::new(
      io::ErrorKind::Unsupported,
      "ssh control bootstrap only supports outbound dial",
    )))
  }
}

/// Server-side [`ControlChannel`] speaking `MPCTL1\n` + length-prefixed [`ControlMsg`]
/// over OS `stdin`/`stdout` (or custom blocking streams) via background pipe threads.
pub struct StdioControlChannel {
  remote: PeerEndpoint,
  rx: Mutex<AsyncRx<mpsc::Ring<Result<ControlMsg>>>>,
  tx: MAsyncTx<mpsc::Ring<Option<Vec<u8>>>>,
}

impl StdioControlChannel {
  /// Emits `MPCTL1\n` on stdout immediately and attaches stdio pipe pump threads.
  pub fn stdio(remote: PeerEndpoint) -> Result<Self> {
    Self::from_pipes(remote, Box::new(io::stdin()), Box::new(io::stdout()))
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
            let mapped = if err.kind() == io::ErrorKind::UnexpectedEof {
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
            let mapped = if err.kind() == io::ErrorKind::UnexpectedEof {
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
    thread::Builder::new()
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
      rx: Mutex::new(in_rx),
      tx: out_tx,
    })
  }
}

impl ControlChannel for StdioControlChannel {
  fn remote_endpoint(&self) -> &PeerEndpoint {
    &self.remote
  }

  async fn send(&self, msg: &ControlMsg) -> mpath_ctl::Result<()> {
    let framed = encode_ctl_frame(msg)?;
    self
      .tx
      .send(Some(framed))
      .await
      .map_err(|_| to_ctl_err(Error::Closed))
  }

  async fn recv(&self) -> mpath_ctl::Result<ControlMsg> {
    let guard = self.rx.lock().await;
    let res = guard.recv().await.map_err(|_| to_ctl_err(Error::Closed))?;
    res.map_err(to_ctl_err)
  }

  async fn close(&self) -> mpath_ctl::Result<()> {
    let _ = self.tx.send(None).await;
    Ok(())
  }
}
