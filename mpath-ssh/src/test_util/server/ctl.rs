use std::{cell::RefCell, rc::Rc, result::Result as StdResult};

use hio::{
  JoinHandle,
  chan::{AsyncRx, MAsyncTx, mpsc},
  spawn_local,
  sync::Mutex,
};
use mpath_codec::{Decode, Reader};
use mpath_ctl::{ControlChannel, ControlMsg, Error as CtlError, PeerEndpoint, Result as CtlResult};

use super::{
  MockKexMeta, MockRxState, MockSshBuf, MockSshReader, MockSshSession, MockTxState,
  SSH_MSG_KEXINIT, run_kex_halves,
};
use crate::{CTL_PRELUDE, Error, Result, ctl::encode_ctl_frame};

pub(super) const SSH_MSG_CHANNEL_OPEN: u8 = 90;
pub(super) const SSH_MSG_CHANNEL_OPEN_CONFIRMATION: u8 = 91;
pub(super) const SSH_MSG_CHANNEL_DATA: u8 = 94;
const SSH_MSG_CHANNEL_EXTENDED_DATA: u8 = 95;
pub(super) const SSH_MSG_CHANNEL_EOF: u8 = 96;
pub(super) const SSH_MSG_CHANNEL_CLOSE: u8 = 97;
const SSH_MSG_CHANNEL_REQUEST: u8 = 98;
const SSH_MSG_CHANNEL_SUCCESS: u8 = 99;

const CHAN_WINDOW: u32 = 256 * 1024;
const CHAN_MAX_PKT: u32 = 32 * 1024;
const CTL_KIND_REPLY: u16 = 0x0106;

type CtlRx = AsyncRx<mpsc::Ring<StdResult<ControlMsg, CtlError>>>;
type CtlTx = MAsyncTx<mpsc::Ring<Option<ControlMsg>>>;

/// One parsed `SSH_MSG_CHANNEL_OPEN` request.
pub struct ChannelOpen {
  pub chan_type: String,
  pub local_id: u32,
  pub dst: Option<(String, u16)>,
}

/// Behavior of [`MockSshSession::serve_ctl`].
#[derive(Clone, Default)]
pub struct CtlEchoCfg {
  /// Reply `exit 127` with `sh: msync: not found` instead of serving the control channel.
  pub missing_cmd: bool,
  /// Queue this message before entering the echo loop.
  pub pre_send: Option<ControlMsg>,
  /// Initiate a server-side rekey after the prelude (and optional `pre_send`).
  pub server_rekey: bool,
  /// Fixed reply payload; `None` echoes the request payload.
  pub fixed_reply: Option<&'static [u8]>,
  /// Stop after this many control messages; `0` serves until EOF/close.
  pub max_msg: usize,
}

/// Server-side [`ControlChannel`] bridged onto an accepted SSH `"exec"` channel.
pub struct MockControlChannel {
  remote: PeerEndpoint,
  rx: Mutex<CtlRx>,
  tx: RefCell<Option<CtlTx>>,
  rx_task: RefCell<Option<JoinHandle<()>>>,
  tx_task: RefCell<Option<JoinHandle<()>>>,
}

impl Drop for MockControlChannel {
  fn drop(&mut self) {
    drop(self.tx.borrow_mut().take());
    if let Some(t) = self.rx_task.borrow_mut().take() {
      t.abort();
    }
    if let Some(t) = self.tx_task.borrow_mut().take() {
      t.abort();
    }
  }
}

impl ControlChannel for MockControlChannel {
  fn remote_endpoint(&self) -> &PeerEndpoint {
    &self.remote
  }

  async fn send(&self, msg: &ControlMsg) -> CtlResult<()> {
    let tx = self.tx.borrow().clone().ok_or(CtlError::Closed)?;
    tx.send(Some(msg.clone()))
      .await
      .map_err(|_| CtlError::Closed)
  }

  async fn recv(&self) -> CtlResult<ControlMsg> {
    self
      .rx
      .lock()
      .await
      .recv()
      .await
      .map_err(|_| CtlError::Closed)?
  }

  async fn close(&self) -> CtlResult<()> {
    let tx_opt = self.tx.borrow_mut().take();
    if let Some(tx) = tx_opt {
      let _ = tx.send(None).await;
    }
    let tx_task = self.tx_task.borrow_mut().take();
    if let Some(t) = tx_task {
      let _ = t.await;
    }
    let rx_task = self.rx_task.borrow_mut().take();
    if let Some(t) = rx_task {
      t.abort();
    }
    Ok(())
  }
}

impl MockSshSession {
  /// Reads a channel-open request (confirming it) and returns its type and target.
  pub async fn accept_channel_open(&mut self) -> Result<ChannelOpen> {
    let open = loop {
      let pkt = self.read_packet().await?;
      match pkt.first().copied() {
        Some(SSH_MSG_KEXINIT) => self.run_kex(false, Some(pkt)).await?,
        Some(SSH_MSG_CHANNEL_OPEN) => break pkt,
        Some(_) => {}
        None => return Err(Error::Protocol("empty mock ssh payload".into())),
      }
    };
    let mut r = MockSshReader::new(&open[1..]);
    let chan_type = r.str()?.to_string();
    let local_id = r.u32()?;
    let _init_win = r.u32()?;
    let _max_pkt = r.u32()?;
    let dst = if chan_type == "direct-tcpip" {
      let host = r.str()?.to_string();
      let port = u16::try_from(r.u32()?).unwrap_or(0);
      let _orig_host = r.str()?;
      let _orig_port = r.u32()?;
      Some((host, port))
    } else {
      None
    };
    let mut conf = MockSshBuf::with_msg(SSH_MSG_CHANNEL_OPEN_CONFIRMATION);
    conf.u32(local_id);
    conf.u32(77);
    conf.u32(CHAN_WINDOW);
    conf.u32(CHAN_MAX_PKT);
    self.write_packet(conf.as_slice()).await?;
    Ok(ChannelOpen {
      chan_type,
      local_id,
      dst,
    })
  }

  /// Acknowledges an `"exec"` channel request for `cli_chan` and returns the command string.
  pub async fn accept_exec(&mut self, cli_chan: u32) -> Result<String> {
    let exec = loop {
      let pkt = self.read_packet().await?;
      match pkt.first().copied() {
        Some(SSH_MSG_KEXINIT) => self.run_kex(false, Some(pkt)).await?,
        Some(SSH_MSG_CHANNEL_REQUEST) => break pkt,
        Some(_) => {}
        None => return Err(Error::Protocol("empty mock ssh payload".into())),
      }
    };
    let mut er = MockSshReader::new(&exec[1..]);
    let _rchan = er.u32()?;
    let _rtype = er.str()?;
    let _want = er.bool()?;
    let cmd = er.str()?.to_string();
    let mut succ = MockSshBuf::with_msg(SSH_MSG_CHANNEL_SUCCESS);
    succ.u32(cli_chan);
    self.write_packet(succ.as_slice()).await?;
    Ok(cmd)
  }

  /// Sends stderr diagnostic, exit status 127, and channel EOF for a missing remote binary.
  pub async fn send_missing_cmd(&mut self, cli_chan: u32, stderr_msg: &[u8]) -> Result<()> {
    let mut err = MockSshBuf::with_msg(SSH_MSG_CHANNEL_EXTENDED_DATA);
    err.u32(cli_chan);
    err.u32(1);
    err.bytes(stderr_msg);
    self.write_packet(err.as_slice()).await?;
    let mut exit = MockSshBuf::with_msg(SSH_MSG_CHANNEL_REQUEST);
    exit.u32(cli_chan);
    exit.str("exit-status");
    exit.bool(false);
    exit.u32(127);
    self.write_packet(exit.as_slice()).await?;
    let mut eof = MockSshBuf::with_msg(SSH_MSG_CHANNEL_EOF);
    eof.u32(cli_chan);
    self.write_packet(eof.as_slice()).await
  }

  /// Sends `SSH_MSG_CHANNEL_DATA` on `cli_chan`.
  pub async fn send_channel_data(&mut self, cli_chan: u32, data: &[u8]) -> Result<()> {
    let mut pkt = MockSshBuf::with_msg(SSH_MSG_CHANNEL_DATA);
    pkt.u32(cli_chan);
    pkt.bytes(data);
    self.write_packet(pkt.as_slice()).await
  }

  /// Sends the `MPCTL1\n` control prelude on `cli_chan`.
  pub async fn send_prelude(&mut self, cli_chan: u32) -> Result<()> {
    self.send_channel_data(cli_chan, CTL_PRELUDE).await
  }

  /// Reads the next channel data payload, transparently handling rekey and EOF/close.
  pub async fn read_channel_data(&mut self) -> Result<Option<(u32, Vec<u8>)>> {
    loop {
      let pkt = self.read_packet().await?;
      match pkt.first().copied() {
        Some(SSH_MSG_KEXINIT) => self.run_kex(false, Some(pkt)).await?,
        Some(SSH_MSG_CHANNEL_DATA) => {
          let mut r = MockSshReader::new(&pkt[1..]);
          let chan = r.u32()?;
          let data = r.bytes()?.to_vec();
          return Ok(Some((chan, data)));
        }
        Some(SSH_MSG_CHANNEL_EOF | SSH_MSG_CHANNEL_CLOSE) => return Ok(None),
        Some(_) => {}
        None => return Err(Error::Protocol("empty mock ssh payload".into())),
      }
    }
  }

  /// Converts an open SSH `"exec"` session into a [`MockControlChannel`] bridge.
  #[must_use]
  pub fn into_ctl_channel(self, cli_chan: u32, remote: PeerEndpoint) -> MockControlChannel {
    let mut meta = MockKexMeta {
      v_c: self.v_c,
      v_s: self.v_s,
      session_id: self.session_id,
      cipher_kind: self.cipher_kind,
      host_key: self.host_key,
      strict: self.strict,
    };
    let mut rx_state = MockRxState {
      rd: self.rd,
      in_cipher: self.in_cipher,
      rx_seq: self.rx_seq,
      stash: self.stash,
      pending: self.pending,
    };
    let tx_shared = Rc::new(Mutex::new(MockTxState {
      wr: self.wr,
      out_cipher: self.out_cipher,
      tx_seq: self.tx_seq,
    }));
    let tx_rx = Rc::clone(&tx_shared);

    let (in_tx, in_rx) = mpsc::bounded_async::<StdResult<ControlMsg, CtlError>>(64);
    let (out_tx, mut out_rx) = mpsc::bounded_async::<Option<ControlMsg>>(64);

    let rx_task = spawn_local(async move {
      let mut stream_buf = Vec::new();
      loop {
        let pkt = if let Some(p) = rx_state.pending.pop_front() {
          p
        } else {
          let Ok(p) = rx_state.read_wire().await else {
            break;
          };
          p
        };
        match pkt.first().copied() {
          Some(SSH_MSG_KEXINIT) => {
            let mut tx_guard = tx_rx.lock().await;
            let mut rx_ref = rx_state.as_mut();
            let mut tx_ref = tx_guard.as_mut();
            if run_kex_halves(&mut meta, &mut rx_ref, &mut tx_ref, false, Some(pkt))
              .await
              .is_err()
            {
              break;
            }
          }
          Some(SSH_MSG_CHANNEL_DATA) => {
            let Ok(dr) = MockSshReader::new(&pkt[1..]).into_data() else {
              break;
            };
            stream_buf.extend_from_slice(&dr);
            while let Some(Ok(msg)) = pop_ctl_msg(&mut stream_buf) {
              if in_tx.send(Ok(msg)).await.is_err() {
                return;
              }
            }
          }
          Some(SSH_MSG_CHANNEL_EOF | SSH_MSG_CHANNEL_CLOSE) => break,
          _ => {}
        }
      }
      let _ = in_tx.try_send(Err(CtlError::Closed));
    });

    let tx_task = spawn_local(async move {
      while let Ok(Some(msg)) = out_rx.recv().await {
        let Ok(framed) = encode_frame(&msg) else {
          break;
        };
        let mut pkt = MockSshBuf::with_msg(SSH_MSG_CHANNEL_DATA);
        pkt.u32(cli_chan);
        pkt.bytes(&framed);
        let mut guard = tx_shared.lock().await;
        if guard.write_pkt(pkt.as_slice()).await.is_err() {
          break;
        }
      }
      let mut exit_req = MockSshBuf::with_msg(SSH_MSG_CHANNEL_REQUEST);
      exit_req.u32(cli_chan);
      exit_req.str("exit-status");
      exit_req.bool(false);
      exit_req.u32(0);
      let mut guard = tx_shared.lock().await;
      let _ = guard.write_pkt(exit_req.as_slice()).await;
    });

    MockControlChannel {
      remote,
      rx: Mutex::new(in_rx),
      tx: RefCell::new(Some(out_tx)),
      rx_task: RefCell::new(Some(rx_task)),
      tx_task: RefCell::new(Some(tx_task)),
    }
  }

  /// Serves an `"exec"` control channel by echoing each [`ControlMsg`] back.
  pub async fn serve_ctl(mut self, cfg: CtlEchoCfg) -> Result<()> {
    let open = self.accept_channel_open().await?;
    let cli_chan = open.local_id;
    let _cmd = self.accept_exec(cli_chan).await?;

    if cfg.missing_cmd {
      return self
        .send_missing_cmd(cli_chan, b"sh: msync: not found\n")
        .await;
    }

    self.send_prelude(cli_chan).await?;
    if let Some(msg) = cfg.pre_send {
      self
        .send_channel_data(cli_chan, &encode_frame(&msg)?)
        .await?;
    }
    if cfg.server_rekey {
      self.run_kex(false, None).await?;
    }

    let mut ctl_buf = Vec::new();
    let mut served = 0usize;
    loop {
      let Some((_chan, data)) = self.read_channel_data().await? else {
        break;
      };
      ctl_buf.extend_from_slice(&data);
      while let Some(res) = pop_ctl_msg(&mut ctl_buf) {
        let msg = res?;
        let reply_payload = cfg
          .fixed_reply
          .map_or_else(|| msg.payload.clone(), |bytes| bytes.to_vec());
        let reply = ControlMsg::new(CTL_KIND_REPLY, msg.req_id, reply_payload);
        self
          .send_channel_data(cli_chan, &encode_frame(&reply)?)
          .await?;
        served += 1;
        if cfg.max_msg != 0 && served >= cfg.max_msg {
          return Ok(());
        }
      }
    }
    Ok(())
  }
}

impl<'a> MockSshReader<'a> {
  fn into_data(mut self) -> Result<Vec<u8>> {
    let _chan = self.u32()?;
    Ok(self.bytes()?.to_vec())
  }
}

fn pop_ctl_msg(buf: &mut Vec<u8>) -> Option<Result<ControlMsg>> {
  let prefix = buf.first_chunk::<4>()?;
  let mlen = usize::try_from(u32::from_be_bytes(*prefix)).ok()?;
  let total = mlen.checked_add(4)?;
  if mlen == 0 || buf.len() < total {
    return None;
  }
  let mut r = Reader::new(&buf[4..total]);
  let res = ControlMsg::decode(&mut r).map_err(Error::from);
  buf.drain(..total);
  Some(res)
}

fn encode_frame(msg: &ControlMsg) -> Result<Vec<u8>> {
  encode_ctl_frame(msg).map_err(|_| Error::Protocol("mock control frame encode failed".into()))
}
