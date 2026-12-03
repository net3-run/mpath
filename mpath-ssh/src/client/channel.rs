use std::{cell::RefCell, collections::VecDeque, net::IpAddr, rc::Rc};

use hio::sync::Notify;

use super::{
  INIT_WINDOW_BYTE, MAX_STDERR_LEN, SSH_MSG_CHANNEL_CLOSE, SSH_MSG_CHANNEL_DATA,
  SSH_MSG_CHANNEL_EOF, SSH_MSG_CHANNEL_EXTENDED_DATA, SSH_MSG_CHANNEL_FAILURE,
  SSH_MSG_CHANNEL_REQUEST, SSH_MSG_CHANNEL_WINDOW_ADJUST, WINDOW_REPLENISH_AT,
  packet::{maybe_rekey_before_send, recv_non_conn_packet_locked},
};
use crate::{
  Error, Result,
  transport::{RekeyState, SshRxLock, SshTxLock},
  wire::{SshBuf, SshReader},
};

pub(crate) struct ChanState {
  pub(super) remote_win: u32,
  pub(super) eof: bool,
  pub(super) closed: bool,
  pub(super) sent_eof: bool,
  pub(super) sent_close: bool,
  pub(super) exit_status: Option<u32>,
  pub(super) stderr: String,
  pub(super) rx_buf: VecDeque<Vec<u8>>,
  win_notify: Rc<Notify>,
}

impl ChanState {
  pub(super) fn new(remote_win: u32) -> Self {
    Self {
      remote_win,
      eof: false,
      closed: false,
      sent_eof: false,
      sent_close: false,
      exit_status: None,
      stderr: String::new(),
      rx_buf: VecDeque::new(),
      win_notify: Rc::new(Notify::new()),
    }
  }

  fn wake_writer(&self) {
    self.win_notify.notify_waiter_li();
  }
}

struct WakeOnDrop {
  state: Rc<RefCell<ChanState>>,
  rekey: Rc<RefCell<RekeyState>>,
}

impl Drop for WakeOnDrop {
  fn drop(&mut self) {
    if let Ok(st) = self.state.try_borrow() {
      st.wake_writer();
    }
    if let Ok(st) = self.rekey.try_borrow()
      && st.in_progress
    {
      st.done_notify.notify_waiter_li();
    }
  }
}

/// Receive half of an open SSH `"exec"` or `"direct-tcpip"` channel.
pub(crate) struct SshExecReader {
  pub(super) rx: SshRxLock,
  pub(super) tx: SshTxLock,
  pub(super) rekey: Rc<RefCell<RekeyState>>,
  pub(super) remote_ip: IpAddr,
  pub(super) local_id: u32,
  pub(super) remote_id: u32,
  pub(super) local_win: u32,
  pub(super) state: Rc<RefCell<ChanState>>,
}

/// Transmit half of an open SSH `"exec"` or `"direct-tcpip"` channel.
pub(crate) struct SshExecWriter {
  pub(super) rx: SshRxLock,
  pub(super) tx: SshTxLock,
  pub(super) rekey: Rc<RefCell<RekeyState>>,
  pub(super) local_id: u32,
  pub(super) remote_id: u32,
  pub(super) remote_max_pkt: u32,
  pub(super) state: Rc<RefCell<ChanState>>,
}

impl SshExecReader {
  fn is_eof_or_closed(&self) -> bool {
    let st = self.state.borrow();
    st.eof || st.closed
  }

  async fn credit_local_win(&mut self, len: usize) -> Result<()> {
    let n32 = u32::try_from(len).unwrap_or(0);
    self.local_win = self.local_win.saturating_sub(n32);
    if self.local_win >= WINDOW_REPLENISH_AT || self.is_eof_or_closed() {
      return Ok(());
    }
    maybe_rekey_before_send(&self.rx, &self.tx, &self.rekey).await?;
    if self.is_eof_or_closed() {
      return Ok(());
    }
    let add = INIT_WINDOW_BYTE.saturating_sub(self.local_win);
    if add == 0 {
      return Ok(());
    }
    self.local_win = self.local_win.saturating_add(add);
    let mut adj = SshBuf::with_msg(SSH_MSG_CHANNEL_WINDOW_ADJUST);
    adj.u32(self.remote_id);
    adj.u32(add);
    let mut tx = self.tx.lock().await;
    tx.send_packet(adj.as_slice()).await
  }

  /// Reads the next chunk of remote stdout, returning `None` on EOF/close.
  pub(crate) async fn read_stdout_chunk(&mut self) -> Result<Option<Vec<u8>>> {
    let _wake = WakeOnDrop {
      state: Rc::clone(&self.state),
      rekey: Rc::clone(&self.rekey),
    };
    loop {
      let buffered = self.state.borrow_mut().rx_buf.pop_front();
      if let Some(buffered) = buffered {
        self.credit_local_win(buffered.len()).await?;
        if !buffered.is_empty() {
          return Ok(Some(buffered));
        }
      }
      let (eof, closed) = {
        let st = self.state.borrow();
        (st.eof, st.closed)
      };
      if eof || closed {
        return Ok(None);
      }
      let pkt = {
        let mut rx_guard = self.rx.lock().await;
        if !self.state.borrow().rx_buf.is_empty() {
          continue;
        }
        let (eof, closed) = {
          let st = self.state.borrow();
          (st.eof, st.closed)
        };
        if eof || closed {
          return Ok(None);
        }
        recv_non_conn_packet_locked(&mut rx_guard, &self.tx).await?
      };
      if let Some(data) = dispatch_channel_pkt(
        &pkt,
        self.local_id,
        self.remote_id,
        &self.tx,
        &self.rekey,
        &self.state,
      )
      .await?
      {
        self.credit_local_win(data.len()).await?;
        if !data.is_empty() {
          return Ok(Some(data));
        }
      }
    }
  }

  /// Polls remaining control packets briefly to capture trailing `exit-status` after EOF.
  pub(crate) async fn finish_exit_status(&mut self) -> Option<u32> {
    let _wake = WakeOnDrop {
      state: Rc::clone(&self.state),
      rekey: Rc::clone(&self.rekey),
    };
    loop {
      let (closed, exit_status) = {
        let st = self.state.borrow();
        (st.closed, st.exit_status)
      };
      if closed || exit_status.is_some() {
        return exit_status;
      }
      let pkt = {
        let mut rx_guard = self.rx.lock().await;
        let (closed, exit_status) = {
          let st = self.state.borrow();
          (st.closed, st.exit_status)
        };
        if closed || exit_status.is_some() {
          return exit_status;
        }
        let Ok(pkt) = recv_non_conn_packet_locked(&mut rx_guard, &self.tx).await else {
          break;
        };
        pkt
      };
      if dispatch_channel_pkt(
        &pkt,
        self.local_id,
        self.remote_id,
        &self.tx,
        &self.rekey,
        &self.state,
      )
      .await
      .is_err()
      {
        break;
      }
    }
    self.state.borrow().exit_status
  }

  pub(crate) fn stderr(&self) -> String {
    self.state.borrow().stderr.clone()
  }
}

impl SshExecWriter {
  pub(crate) fn stderr(&self) -> String {
    self.state.borrow().stderr.clone()
  }

  /// Writes `data` to remote stdin, waiting for peer window adjustments if needed.
  pub(crate) async fn write_stdin(&mut self, data: &[u8]) -> Result<()> {
    let mut off = 0usize;
    while off < data.len() {
      loop {
        let (closed_or_eof, remote_win) = {
          let st = self.state.borrow();
          (st.closed || st.sent_eof, st.remote_win)
        };
        if closed_or_eof {
          return Err(Error::Closed);
        }
        if remote_win > 0 {
          break;
        }
        if let Ok(rx_guard) = self.rx.try_lock() {
          let _wake = WakeOnDrop {
            state: Rc::clone(&self.state),
            rekey: Rc::clone(&self.rekey),
          };
          let mut rx_guard = rx_guard;
          let pkt = recv_non_conn_packet_locked(&mut rx_guard, &self.tx).await?;
          drop(rx_guard);
          if let Some(early_data) = dispatch_channel_pkt(
            &pkt,
            self.local_id,
            self.remote_id,
            &self.tx,
            &self.rekey,
            &self.state,
          )
          .await?
            && !early_data.is_empty()
          {
            self.state.borrow_mut().rx_buf.push_back(early_data);
          }
        } else {
          let notify = {
            let st = self.state.borrow();
            if st.closed || st.sent_eof || st.remote_win > 0 || !self.rx.is_locked() {
              continue;
            }
            Rc::clone(&st.win_notify)
          };
          notify.notified().await;
        }
      }

      maybe_rekey_before_send(&self.rx, &self.tx, &self.rekey).await?;
      let (closed_or_eof, remote_win) = {
        let st = self.state.borrow();
        (st.closed || st.sent_eof, st.remote_win)
      };
      if closed_or_eof {
        return Err(Error::Closed);
      }
      if remote_win == 0 {
        continue;
      }
      let allow = usize::try_from(remote_win.min(self.remote_max_pkt)).unwrap_or(1024);
      let chunk_len = allow.min(data.len() - off);
      let mut msg = SshBuf::with_msg(SSH_MSG_CHANNEL_DATA);
      msg.u32(self.remote_id);
      msg.bytes(&data[off..off + chunk_len]);
      {
        let mut tx = self.tx.lock().await;
        tx.send_packet(msg.as_slice()).await?;
      }
      let mut st = self.state.borrow_mut();
      st.remote_win = st
        .remote_win
        .saturating_sub(u32::try_from(chunk_len).unwrap_or(st.remote_win));
      off += chunk_len;
    }
    Ok(())
  }

  async fn send_channel_ctrl(&self, msg_type: u8) -> Result<()> {
    maybe_rekey_before_send(&self.rx, &self.tx, &self.rekey).await?;
    let mut msg = SshBuf::with_msg(msg_type);
    msg.u32(self.remote_id);
    let mut tx = self.tx.lock().await;
    tx.send_packet(msg.as_slice()).await
  }

  /// Sends RFC 4254 `SSH_MSG_CHANNEL_EOF`.
  pub(crate) async fn send_eof(&mut self) -> Result<()> {
    {
      let mut st = self.state.borrow_mut();
      if st.closed || st.sent_eof {
        return Ok(());
      }
      st.sent_eof = true;
    }
    self.send_channel_ctrl(SSH_MSG_CHANNEL_EOF).await
  }

  /// Sends `SSH_MSG_CHANNEL_CLOSE` cleanly.
  pub(crate) async fn close(&mut self) -> Result<()> {
    {
      let mut st = self.state.borrow_mut();
      if st.sent_close {
        return Ok(());
      }
      st.sent_close = true;
    }
    self.send_channel_ctrl(SSH_MSG_CHANNEL_CLOSE).await
  }
}

/// Bidirectional stream over an open SSH `"exec"` or `"direct-tcpip"` channel.
pub struct SshExecChannel {
  pub(super) reader: SshExecReader,
  pub(super) writer: SshExecWriter,
}

impl SshExecChannel {
  #[must_use]
  pub const fn remote_ip(&self) -> IpAddr {
    self.reader.remote_ip
  }

  #[must_use]
  pub fn exit_status(&self) -> Option<u32> {
    self.reader.state.borrow().exit_status
  }

  #[must_use]
  pub fn stderr(&self) -> String {
    self.reader.stderr()
  }

  /// Writes `data` to remote stdin, waiting for peer window adjustments if needed.
  pub async fn write_stdin(&mut self, data: &[u8]) -> Result<()> {
    self.writer.write_stdin(data).await
  }

  /// Reads the next chunk of remote stdout, returning `None` on EOF/close.
  pub async fn read_stdout_chunk(&mut self) -> Result<Option<Vec<u8>>> {
    self.reader.read_stdout_chunk().await
  }

  /// Polls remaining control packets briefly to capture trailing `exit-status` after EOF.
  pub async fn finish_exit_status(&mut self) -> Option<u32> {
    self.reader.finish_exit_status().await
  }

  /// Sends RFC 4254 `SSH_MSG_CHANNEL_EOF`.
  pub async fn send_eof(&mut self) -> Result<()> {
    self.writer.send_eof().await
  }

  /// Sends `SSH_MSG_CHANNEL_CLOSE` cleanly.
  pub async fn close(&mut self) -> Result<()> {
    self.writer.close().await
  }

  pub(crate) fn split(self) -> (SshExecReader, SshExecWriter) {
    (self.reader, self.writer)
  }
}

pub(crate) async fn dispatch_channel_pkt(
  pkt: &[u8],
  local_id: u32,
  remote_id: u32,
  tx: &SshTxLock,
  rekey: &Rc<RefCell<RekeyState>>,
  state: &Rc<RefCell<ChanState>>,
) -> Result<Option<Vec<u8>>> {
  match pkt.first().copied() {
    Some(SSH_MSG_CHANNEL_DATA) => {
      let mut r = SshReader::new(&pkt[1..]);
      if r.u32()? != local_id {
        return Ok(None);
      }
      return Ok(Some(r.bytes()?.to_vec()));
    }
    Some(SSH_MSG_CHANNEL_WINDOW_ADJUST) => {
      let mut r = SshReader::new(&pkt[1..]);
      if r.u32()? == local_id {
        let add = r.u32()?;
        let mut st = state.borrow_mut();
        st.remote_win = st.remote_win.saturating_add(add);
        st.wake_writer();
      }
    }
    Some(SSH_MSG_CHANNEL_EXTENDED_DATA) => {
      let mut r = SshReader::new(&pkt[1..]);
      if r.u32()? == local_id {
        let _dtype = r.u32()?;
        let bytes = r.bytes()?;
        append_stderr(&mut state.borrow_mut().stderr, bytes);
      }
    }
    Some(SSH_MSG_CHANNEL_REQUEST) => {
      let mut r = SshReader::new(&pkt[1..]);
      if r.u32()? == local_id {
        let kind = r.str()?;
        let want_reply = r.bool()?;
        if kind == "exit-status" && r.remaining() >= 4 {
          state.borrow_mut().exit_status = Some(r.u32()?);
        }
        if want_reply && !rekey.borrow().in_progress {
          let mut msg = SshBuf::with_msg(SSH_MSG_CHANNEL_FAILURE);
          msg.u32(remote_id);
          let mut tx_guard = tx.lock().await;
          tx_guard.send_packet(msg.as_slice()).await?;
        }
      }
    }
    Some(SSH_MSG_CHANNEL_EOF) => {
      let mut r = SshReader::new(&pkt[1..]);
      if r.u32()? == local_id {
        let mut st = state.borrow_mut();
        st.eof = true;
        st.wake_writer();
      }
    }
    Some(SSH_MSG_CHANNEL_CLOSE) => {
      let mut r = SshReader::new(&pkt[1..]);
      if r.u32()? == local_id {
        let send_close = {
          let mut st = state.borrow_mut();
          st.eof = true;
          st.closed = true;
          st.wake_writer();
          if st.sent_close {
            false
          } else {
            st.sent_close = true;
            true
          }
        };
        if send_close && !rekey.borrow().in_progress {
          let mut msg = SshBuf::with_msg(SSH_MSG_CHANNEL_CLOSE);
          msg.u32(remote_id);
          let mut tx_guard = tx.lock().await;
          let _ = tx_guard.send_packet(msg.as_slice()).await;
        }
      }
    }
    _ => {}
  }
  Ok(None)
}

fn append_stderr(dst: &mut String, bytes: &[u8]) {
  if dst.len() >= MAX_STDERR_LEN {
    return;
  }
  let s = String::from_utf8_lossy(bytes);
  let avail = MAX_STDERR_LEN - dst.len();
  if s.len() <= avail {
    dst.push_str(&s);
  } else {
    let end = s.floor_char_boundary(avail);
    dst.push_str(&s[..end]);
  }
}
