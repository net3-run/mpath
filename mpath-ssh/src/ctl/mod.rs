use std::net::IpAddr;

use hio::{sync::Mutex, time::timeout};
use mpath_codec::{decode_exact, encode_u32_framed};
use mpath_ctl::{ControlChannel, ControlMsg, MAX_MSG_PAYLOAD, PeerEndpoint};

use crate::{
  Error, Result,
  auth::DEFAULT_HANDSHAKE_TIMEOUT,
  client::{SshExecChannel, SshExecReader, SshExecWriter},
  error::to_ctl_err,
};

mod stdio;

pub use stdio::StdioControlChannel;

/// Magic prelude emitted on remote stdout once `msync --server` enters stdio control mode.
pub const CTL_PRELUDE: &[u8] = b"MPCTL1\n";

const MAX_PRELUDE_GARBAGE: usize = 4096;
pub(crate) const CTL_SCRATCH_CAP: usize = MAX_MSG_PAYLOAD + 64;

pub(crate) fn encode_ctl_frame(msg: &ControlMsg) -> mpath_ctl::Result<Vec<u8>> {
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

/// Framed [`ControlChannel`] multiplexed inside an SSHv2 `"exec"` stream
/// (`MPCTL1\n` + `[u32_be len | ControlMsg]`).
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

pub(crate) fn decode_ctl_frame(stash: &mut Vec<u8>) -> Result<Option<ControlMsg>> {
  let Some(total) = ctl_frame_len(stash)? else {
    return Ok(None);
  };
  let Some(body) = stash.get(4..total) else {
    return Ok(None);
  };
  let msg = decode_exact(body).map_err(Error::from)?;
  stash.drain(..total);
  Ok(Some(msg))
}

/// Returns the complete on-wire frame size once the 4-byte prefix is buffered.
fn ctl_frame_len(stash: &[u8]) -> Result<Option<usize>> {
  let Some(prefix) = stash.first_chunk::<4>() else {
    return Ok(None);
  };
  let len = usize::try_from(u32::from_be_bytes(*prefix))
    .map_err(|_| Error::Protocol("control frame length overflow".into()))?;
  if len == 0 || len > CTL_SCRATCH_CAP {
    return Err(Error::Protocol(format!(
      "invalid control frame size: {len}"
    )));
  }
  4usize
    .checked_add(len)
    .ok_or_else(|| Error::Protocol("control frame length overflow".into()))
    .map(Some)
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
    loop {
      if let Some(msg) = decode_ctl_frame(&mut ctl_rx.stash).map_err(to_ctl_err)? {
        return Ok(msg);
      }
      let want = ctl_frame_len(&ctl_rx.stash)
        .map_err(to_ctl_err)?
        .unwrap_or(4);
      ensure_stdout_bytes(&mut ctl_rx, want)
        .await
        .map_err(to_ctl_err)?;
    }
  }

  async fn close(&self) -> mpath_ctl::Result<()> {
    let mut guard = self.tx.lock().await;
    let _ = guard.send_eof().await;
    guard.close().await.map_err(to_ctl_err)
  }
}
