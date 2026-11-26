use std::{
  cell::RefCell,
  collections::VecDeque,
  future::poll_fn,
  net::{IpAddr, SocketAddr, ToSocketAddrs},
  rc::Rc,
  sync::atomic::{AtomicU32, Ordering},
  task::{Poll, Waker},
};

use qio::{
  dns::{self, DnsCfg, Resolver, interleave_addr_li, race_connect, race_resolve},
  net::NetCore,
  tcp::TcpStream,
};

use crate::{
  Error, Result,
  auth::{SshAuthConfig, authenticate},
  config::SshTarget,
  kex::perform_kex,
  transport::{SshRx, SshRxLock, SshTransport, SshTxLock},
  wire::{SshBuf, SshReader},
};

const SSH_MSG_DISCONNECT: u8 = 1;
const SSH_MSG_IGNORE: u8 = 2;
const SSH_MSG_DEBUG: u8 = 4;
const SSH_MSG_EXT_INFO: u8 = 7;
const SSH_MSG_GLOBAL_REQUEST: u8 = 80;
const SSH_MSG_REQUEST_FAILURE: u8 = 82;
const SSH_MSG_CHANNEL_OPEN: u8 = 90;
const SSH_MSG_CHANNEL_OPEN_CONFIRMATION: u8 = 91;
const SSH_MSG_CHANNEL_OPEN_FAILURE: u8 = 92;
const SSH_MSG_CHANNEL_WINDOW_ADJUST: u8 = 93;
const SSH_MSG_CHANNEL_DATA: u8 = 94;
const SSH_MSG_CHANNEL_EXTENDED_DATA: u8 = 95;
const SSH_MSG_CHANNEL_EOF: u8 = 96;
const SSH_MSG_CHANNEL_CLOSE: u8 = 97;
const SSH_MSG_CHANNEL_REQUEST: u8 = 98;
const SSH_MSG_CHANNEL_SUCCESS: u8 = 99;
const SSH_MSG_CHANNEL_FAILURE: u8 = 100;

const INIT_WINDOW_BYTE: u32 = 2 * 1024 * 1024;
const WINDOW_REPLENISH_AT: u32 = 1024 * 1024;
const MAX_PACKET_BYTE: u32 = 32 * 1024;
const MAX_STDERR_LEN: usize = 16 * 1024;

static NEXT_CHAN_ID: AtomicU32 = AtomicU32::new(0);

/// Opens a TCP stream to `host:port`, resolving names through the qio DNS layer.
///
/// A literal IP takes the direct path. A name is first resolved by the
/// thread-free happy-eyeballs resolver and raced across the returned addresses;
/// when that layer fails, the system resolver runs on the blocking pool so
/// `/etc/hosts` and platform name resolution keep working.
async fn connect_tcp(host: &str, port: u16) -> Result<TcpStream> {
  let core = NetCore::new(
    qio::try_current_driver()
      .ok_or_else(|| Error::Protocol("SshClient::connect requires a qio Runtime".into()))?,
  );
  if let Ok(ip) = host.parse::<IpAddr>() {
    return TcpStream::connect(core, SocketAddr::new(ip, port))
      .await
      .map_err(Error::from_io);
  }
  match connect_resolved(&core, host, port).await {
    Ok(stream) => Ok(stream),
    Err(_) => connect_system(&core, host, port).await,
  }
}

/// Resolves `host` with the qio resolver and races the interleaved addresses.
async fn connect_resolved(core: &NetCore, host: &str, port: u16) -> Result<TcpStream> {
  let mut cfg = DnsCfg::new();
  dns::load_system_cfg(&mut cfg);
  let resolver = Resolver::new(core.clone(), cfg);
  let (v6_li, v4_li) = race_resolve(&resolver, host).await?;
  let addr_li = interleave_addr_li(&v6_li, &v4_li, port);
  if addr_li.is_empty() {
    return Err(Error::Config(format!(
      "ssh hostname '{host}' resolved to no address"
    )));
  }
  let dial_core = core.clone();
  race_connect(addr_li, dns::CONNECT_DELAY, move |addr| {
    let core = dial_core.clone();
    async move { TcpStream::connect(core, addr).await }
  })
  .await
  .map_err(Error::from)
}

/// Resolves `host` with the blocking system resolver and dials each address.
async fn connect_system(core: &NetCore, host: &str, port: u16) -> Result<TcpStream> {
  let query_host = host.to_string();
  let addr_li = qio::spawn_blocking(move || {
    (query_host.as_str(), port)
      .to_socket_addrs()
      .map(|it| it.collect::<Vec<_>>())
  })
  .await
  .map_err(Error::from_io)?
  .map_err(Error::from_io)?;
  let mut last_err = None;
  for addr in addr_li {
    match TcpStream::connect(core.clone(), addr).await {
      Ok(stream) => return Ok(stream),
      Err(err) => last_err = Some(err),
    }
  }
  match last_err {
    Some(err) => Err(Error::from_io(err)),
    None => Err(Error::Config(format!(
      "ssh hostname '{host}' resolved to no address"
    ))),
  }
}

/// Authenticated `qio` SSHv2 client capable of opening exec channels.
pub struct SshClient {
  rx: SshRxLock,
  tx: SshTxLock,
  remote_ip: IpAddr,
}

impl SshClient {
  /// Connects over `qio::tcp::TcpStream`, completes KEX/host-key check, and authenticates.
  pub async fn connect(target: &SshTarget, auth: &SshAuthConfig) -> Result<Self> {
    let stream = connect_tcp(&target.hostname, target.port).await?;
    Self::connect_stream(stream, target, auth).await
  }

  /// Handshakes over an already-connected `qio::tcp::TcpStream`.
  pub async fn connect_stream(
    stream: TcpStream,
    target: &SshTarget,
    auth: &SshAuthConfig,
  ) -> Result<Self> {
    let mut transport = SshTransport::new(stream)?;
    perform_kex(&mut transport, target).await?;
    authenticate(&mut transport, target, auth).await?;
    let (rx, tx, remote_ip, _session_id) = transport.split();
    Ok(Self { rx, tx, remote_ip })
  }

  /// Resolved peer IP address of the underlying TCP connection.
  #[must_use]
  pub const fn remote_ip(&self) -> IpAddr {
    self.remote_ip
  }

  /// Opens an RFC 4254 `"session"` channel and executes `command` non-interactively via `"exec"`.
  pub async fn exec(&self, command: &str) -> Result<SshExecChannel> {
    let local_id = NEXT_CHAN_ID.fetch_add(1, Ordering::Relaxed);
    let mut open = SshBuf::with_msg(SSH_MSG_CHANNEL_OPEN);
    open.str("session");
    open.u32(local_id);
    open.u32(INIT_WINDOW_BYTE);
    open.u32(MAX_PACKET_BYTE);
    {
      let mut tx = self.tx.lock().await;
      tx.send_packet(open.as_slice()).await?;
    }

    let (remote_id, remote_win, remote_max_pkt) = loop {
      let pkt = recv_non_conn_packet(&self.rx, &self.tx).await?;
      match pkt.first().copied() {
        Some(SSH_MSG_CHANNEL_OPEN_CONFIRMATION) => {
          let mut r = SshReader::new(&pkt[1..]);
          let rec_id = r.u32()?;
          if rec_id != local_id {
            continue;
          }
          let sender_id = r.u32()?;
          let init_win = r.u32()?;
          let max_pkt = r.u32()?;
          break (sender_id, init_win, max_pkt.max(1024));
        }
        Some(SSH_MSG_CHANNEL_OPEN_FAILURE) => {
          let mut r = SshReader::new(&pkt[1..]);
          let rec_id = r.u32()?;
          if rec_id != local_id {
            continue;
          }
          let code = r.u32()?;
          let desc = r.str().unwrap_or("channel open rejected").to_string();
          return Err(Error::ChannelRejected { code, desc });
        }
        _ => continue,
      }
    };

    let mut exec_req = SshBuf::with_msg(SSH_MSG_CHANNEL_REQUEST);
    exec_req.u32(remote_id);
    exec_req.str("exec");
    exec_req.bool(true);
    exec_req.str(command);
    {
      let mut tx = self.tx.lock().await;
      tx.send_packet(exec_req.as_slice()).await?;
    }

    let state = Rc::new(RefCell::new(ChanState {
      remote_win,
      eof: false,
      closed: false,
      sent_eof: false,
      sent_close: false,
      exit_status: None,
      stderr: String::new(),
      win_waiter_li: VecDeque::new(),
    }));

    loop {
      let pkt = recv_non_conn_packet(&self.rx, &self.tx).await?;
      match pkt.first().copied() {
        Some(SSH_MSG_CHANNEL_SUCCESS) => {
          let mut r = SshReader::new(&pkt[1..]);
          if r.u32()? == local_id {
            break;
          }
        }
        Some(SSH_MSG_CHANNEL_FAILURE) => {
          let mut r = SshReader::new(&pkt[1..]);
          if r.u32()? == local_id {
            return Err(Error::Protocol(format!(
              "remote ssh server rejected exec request for '{command}'"
            )));
          }
        }
        _ => {
          let _ = dispatch_channel_pkt(&pkt, local_id, remote_id, &self.tx, &state).await?;
          if state.borrow().closed {
            break;
          }
        }
      }
    }

    let reader = SshExecReader {
      rx: self.rx.clone(),
      tx: self.tx.clone(),
      remote_ip: self.remote_ip,
      local_id,
      remote_id,
      local_win: INIT_WINDOW_BYTE,
      state: Rc::clone(&state),
    };
    let mut writer = SshExecWriter {
      rx: self.rx.clone(),
      tx: self.tx.clone(),
      local_id,
      remote_id,
      remote_max_pkt,
      state,
    };
    if writer.state.borrow().closed {
      let _ = writer.close().await;
    }
    Ok(SshExecChannel { reader, writer })
  }
}

struct ChanState {
  remote_win: u32,
  eof: bool,
  closed: bool,
  sent_eof: bool,
  sent_close: bool,
  exit_status: Option<u32>,
  stderr: String,
  win_waiter_li: VecDeque<Waker>,
}

impl ChanState {
  fn wake_writers(&mut self) {
    let waiter_li: Vec<Waker> = self.win_waiter_li.drain(..).collect();
    for w in waiter_li {
      w.wake();
    }
  }
}

struct WakeWritersOnDrop(Rc<RefCell<ChanState>>);

impl Drop for WakeWritersOnDrop {
  fn drop(&mut self) {
    self.0.borrow_mut().wake_writers();
  }
}

/// Receive half of an open SSH `"exec"` session channel.
pub(crate) struct SshExecReader {
  rx: SshRxLock,
  tx: SshTxLock,
  remote_ip: IpAddr,
  local_id: u32,
  remote_id: u32,
  local_win: u32,
  state: Rc<RefCell<ChanState>>,
}

/// Transmit half of an open SSH `"exec"` session channel.
pub(crate) struct SshExecWriter {
  rx: SshRxLock,
  tx: SshTxLock,
  local_id: u32,
  remote_id: u32,
  remote_max_pkt: u32,
  state: Rc<RefCell<ChanState>>,
}

impl SshExecReader {
  /// Reads the next chunk of remote stdout, returning `None` on EOF/close.
  pub(crate) async fn read_stdout_chunk(&mut self) -> Result<Option<Vec<u8>>> {
    let _wake = WakeWritersOnDrop(Rc::clone(&self.state));
    loop {
      let (eof, closed) = {
        let st = self.state.borrow();
        (st.eof, st.closed)
      };
      if eof || closed {
        return Ok(None);
      }
      let pkt = recv_non_conn_packet(&self.rx, &self.tx).await?;
      if let Some(data) =
        dispatch_channel_pkt(&pkt, self.local_id, self.remote_id, &self.tx, &self.state).await?
      {
        let n32 = u32::try_from(data.len()).unwrap_or(0);
        self.local_win = self.local_win.saturating_sub(n32);
        if self.local_win < WINDOW_REPLENISH_AT {
          let add = INIT_WINDOW_BYTE.saturating_sub(self.local_win);
          self.local_win = self.local_win.saturating_add(add);
          let mut adj = SshBuf::with_msg(SSH_MSG_CHANNEL_WINDOW_ADJUST);
          adj.u32(self.remote_id);
          adj.u32(add);
          let mut tx = self.tx.lock().await;
          tx.send_packet(adj.as_slice()).await?;
        }
        if !data.is_empty() {
          return Ok(Some(data));
        }
      }
    }
  }

  /// Polls remaining control packets briefly to capture trailing `exit-status` after EOF.
  pub(crate) async fn finish_exit_status(&mut self) -> Option<u32> {
    let _wake = WakeWritersOnDrop(Rc::clone(&self.state));
    loop {
      let (closed, exit_status) = {
        let st = self.state.borrow();
        (st.closed, st.exit_status)
      };
      if closed || exit_status.is_some() {
        return exit_status;
      }
      let Ok(pkt) = recv_non_conn_packet(&self.rx, &self.tx).await else {
        break;
      };
      if dispatch_channel_pkt(&pkt, self.local_id, self.remote_id, &self.tx, &self.state)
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
        let (closed, remote_win) = {
          let st = self.state.borrow();
          (st.closed, st.remote_win)
        };
        if closed {
          return Err(Error::Closed);
        }
        if remote_win > 0 {
          break;
        }
        if let Ok(mut rx_guard) = self.rx.try_lock() {
          let pkt = recv_non_conn_packet_locked(&mut rx_guard, &self.tx).await?;
          drop(rx_guard);
          let _ = dispatch_channel_pkt(&pkt, self.local_id, self.remote_id, &self.tx, &self.state)
            .await?;
        } else {
          poll_fn(|cx| {
            let mut st = self.state.borrow_mut();
            if st.closed || st.remote_win > 0 || !self.rx.is_locked() {
              return Poll::Ready(());
            }
            let w = cx.waker();
            if !st.win_waiter_li.iter().any(|old| old.will_wake(w)) {
              st.win_waiter_li.push_back(w.clone());
            }
            Poll::Pending
          })
          .await;
        }
      }

      let remote_win = self.state.borrow().remote_win;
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

  /// Sends RFC 4254 `SSH_MSG_CHANNEL_EOF`.
  pub(crate) async fn send_eof(&mut self) -> Result<()> {
    {
      let mut st = self.state.borrow_mut();
      if st.closed || st.sent_eof {
        return Ok(());
      }
      st.sent_eof = true;
    }
    let mut msg = SshBuf::with_msg(SSH_MSG_CHANNEL_EOF);
    msg.u32(self.remote_id);
    let mut tx = self.tx.lock().await;
    tx.send_packet(msg.as_slice()).await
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
    let mut msg = SshBuf::with_msg(SSH_MSG_CHANNEL_CLOSE);
    msg.u32(self.remote_id);
    let mut tx = self.tx.lock().await;
    tx.send_packet(msg.as_slice()).await
  }
}

/// Bidirectional stream over an open SSH `"exec"` session channel.
pub struct SshExecChannel {
  reader: SshExecReader,
  writer: SshExecWriter,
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

async fn dispatch_channel_pkt(
  pkt: &[u8],
  local_id: u32,
  remote_id: u32,
  tx: &SshTxLock,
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
        st.wake_writers();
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
        if want_reply {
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
        st.wake_writers();
      }
    }
    Some(SSH_MSG_CHANNEL_CLOSE) => {
      let mut r = SshReader::new(&pkt[1..]);
      if r.u32()? == local_id {
        let send_close = {
          let mut st = state.borrow_mut();
          st.eof = true;
          st.closed = true;
          st.wake_writers();
          if st.sent_close {
            false
          } else {
            st.sent_close = true;
            true
          }
        };
        if send_close {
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

async fn recv_non_conn_packet(rx: &SshRxLock, tx: &SshTxLock) -> Result<Vec<u8>> {
  loop {
    let pkt = {
      let mut rx_guard = rx.lock().await;
      rx_guard.recv_packet().await?
    };
    if let Some(pkt) = handle_global_ssh_pkt(pkt, tx).await? {
      return Ok(pkt);
    }
  }
}

async fn recv_non_conn_packet_locked(rx_guard: &mut SshRx, tx: &SshTxLock) -> Result<Vec<u8>> {
  loop {
    let pkt = rx_guard.recv_packet().await?;
    if let Some(pkt) = handle_global_ssh_pkt(pkt, tx).await? {
      return Ok(pkt);
    }
  }
}

async fn handle_global_ssh_pkt(pkt: Vec<u8>, tx: &SshTxLock) -> Result<Option<Vec<u8>>> {
  if pkt.is_empty() {
    return Err(Error::Protocol("empty ssh payload".into()));
  }
  match pkt[0] {
    SSH_MSG_IGNORE | SSH_MSG_DEBUG | SSH_MSG_EXT_INFO => Ok(None),
    SSH_MSG_DISCONNECT => Err(Error::Closed),
    SSH_MSG_GLOBAL_REQUEST => {
      let mut r = SshReader::new(&pkt[1..]);
      let _name = r.str().unwrap_or("");
      let want_reply = r.bool().unwrap_or(false);
      if want_reply {
        let mut tx_guard = tx.lock().await;
        tx_guard.send_packet(&[SSH_MSG_REQUEST_FAILURE]).await?;
      }
      Ok(None)
    }
    _ => Ok(Some(pkt)),
  }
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
