use std::{
  cell::{Cell, RefCell},
  collections::VecDeque,
  mem::take,
  net::{IpAddr, SocketAddr, ToSocketAddrs},
  rc::Rc,
  time::{Duration, Instant},
};

use qio::{
  dns::{
    self, DEFAULT_CACHE_ENTRY, DnsCache, DnsCfg, Resolver, interleave_addr_li, race_connect,
    race_resolve,
  },
  net::{NetCore, try_current_net_core},
  spawn_blocking,
  sync::Notify,
  tcp::TcpStream,
  time::timeout,
};

use crate::{
  Error, Result,
  auth::{SshAuthConfig, authenticate},
  config::{SshConfigRule, SshTarget, load_ssh_config_cached_async, parse_jump_spec},
  kex::{SSH_MSG_KEXINIT, build_kex_init, perform_kex, perform_rekey},
  transport::{RekeyState, SshByteStream, SshRx, SshRxLock, SshTransport, SshTxLock},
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
const MAX_JUMP_HOP: usize = 8;
const DNS_CFG_TTL: Duration = Duration::from_secs(30);

struct CachedDns {
  loaded_at: Instant,
  cfg: DnsCfg,
  cache: Rc<DnsCache>,
}

thread_local! {
  static DNS_STATE_CACHE: RefCell<Option<CachedDns>> = const { RefCell::new(None) };
}

async fn load_cached_dns(core: &NetCore) -> Result<Resolver> {
  let cached = DNS_STATE_CACHE.with(|cell| {
    let borrow = cell.borrow();
    borrow.as_ref().and_then(|c| {
      (c.loaded_at.elapsed() < DNS_CFG_TTL).then(|| (c.cfg.clone(), Rc::clone(&c.cache)))
    })
  });
  let (cfg, cache) = match cached {
    Some(pair) => pair,
    None => {
      let cfg = spawn_blocking(|| {
        let mut c = DnsCfg::new();
        dns::load_system_cfg(&mut c);
        c
      })
      .await?;
      let cache = DNS_STATE_CACHE.with(|cell| {
        let mut slot = cell.borrow_mut();
        let cache = slot
          .as_ref()
          .map(|c| Rc::clone(&c.cache))
          .unwrap_or_else(|| DnsCache::new(DEFAULT_CACHE_ENTRY));
        *slot = Some(CachedDns {
          loaded_at: Instant::now(),
          cfg: cfg.clone(),
          cache: Rc::clone(&cache),
        });
        cache
      });
      (cfg, cache)
    }
  };
  Ok(Resolver::with_cache(core.clone(), cfg, cache))
}

async fn with_timeout<T>(dur: Duration, fut: impl Future<Output = Result<T>>) -> Result<T> {
  timeout(dur, fut).await.map_err(|_| Error::Timeout)?
}

/// Opens a TCP stream to `host:port`, resolving names through the qio DNS layer.
///
/// A literal IP takes the direct path. A name is first resolved by the
/// thread-free happy-eyeballs resolver and raced across the returned addresses;
/// when that layer fails, the system resolver runs on the blocking pool so
/// `/etc/hosts` and platform name resolution keep working.
async fn connect_tcp(host: &str, port: u16) -> Result<TcpStream> {
  let core = try_current_net_core()
    .ok_or_else(|| Error::Protocol("SshClient::connect requires a qio Runtime".into()))?;
  if let Ok(ip) = host.parse::<IpAddr>() {
    return Ok(TcpStream::connect(core, SocketAddr::new(ip, port)).await?);
  }
  match connect_resolved(&core, host, port).await {
    Ok(stream) => Ok(stream),
    Err(_) => connect_system(&core, host, port).await,
  }
}

/// Resolves `host` with the cached qio resolver and races the interleaved addresses.
async fn connect_resolved(core: &NetCore, host: &str, port: u16) -> Result<TcpStream> {
  let resolver = load_cached_dns(core).await?;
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
  let addr_li = spawn_blocking(move || {
    (query_host.as_str(), port)
      .to_socket_addrs()
      .map(|it| it.collect::<Vec<_>>())
  })
  .await??;
  let mut last_err = None;
  for addr in addr_li {
    match TcpStream::connect(core.clone(), addr).await {
      Ok(stream) => return Ok(stream),
      Err(err) => last_err = Some(err),
    }
  }
  match last_err {
    Some(err) => Err(err.into()),
    None => Err(Error::Config(format!(
      "ssh hostname '{host}' resolved to no address"
    ))),
  }
}

fn build_jump_chain(target: &SshTarget, rule_li: &[SshConfigRule]) -> Result<Vec<SshTarget>> {
  let mut pending = vec![(target.clone(), 0usize)];
  let mut chain = Vec::new();
  while let Some((mut cur, depth)) = pending.pop() {
    if cur.proxy_jump_li.is_empty() {
      chain.push(cur);
      continue;
    }
    if depth >= MAX_JUMP_HOP
      || chain.len() + pending.len() + cur.proxy_jump_li.len() > MAX_JUMP_HOP * 2
    {
      return Err(Error::Config(format!(
        "ssh ProxyJump chain exceeded {MAX_JUMP_HOP} hops"
      )));
    }
    let jump_li = take(&mut cur.proxy_jump_li);
    let policy = cur.host_key_policy;
    pending.push((cur, depth));
    for hop_spec in jump_li.into_iter().rev() {
      let (h_user, h_host, h_port) = parse_jump_spec(&hop_spec);
      let hop_target = SshTarget::resolve_with_rules(
        &h_host,
        h_user.as_deref(),
        h_port,
        None,
        Some(policy),
        rule_li,
      );
      pending.push((hop_target, depth + 1));
    }
  }
  Ok(chain)
}

/// Authenticated `qio` SSHv2 client capable of opening exec and forwarding channels.
pub struct SshClient {
  rx: SshRxLock,
  tx: SshTxLock,
  remote_ip: IpAddr,
  rekey: Rc<RefCell<RekeyState>>,
  io_timeout: Duration,
  next_chan_id: Cell<u32>,
}

impl SshClient {
  /// Connects over `qio::tcp::TcpStream` (honoring any `ProxyJump` hops iteratively over
  /// zero-loopback `"direct-tcpip"` channels), completes KEX/host-key check, and authenticates.
  pub async fn connect(target: &SshTarget, auth: &SshAuthConfig) -> Result<Self> {
    let io_timeout = auth.effective_timeout();
    let chain = if target.proxy_jump_li.is_empty() {
      vec![target.clone()]
    } else {
      let rule_li = load_ssh_config_cached_async().await;
      build_jump_chain(target, &rule_li)?
    };
    let mut hop_iter = chain.into_iter();
    let first = hop_iter
      .next()
      .ok_or_else(|| Error::Config("empty SSH target chain".into()))?;
    let stream = with_timeout(io_timeout, connect_tcp(&first.hostname, first.port)).await?;
    let mut cur = Self::connect_stream(stream, &first, auth).await?;

    for hop in hop_iter {
      let direct = with_timeout(io_timeout, cur.open_direct_tcpip(&hop.hostname, hop.port)).await?;
      let peer_ip = hop
        .hostname
        .parse::<IpAddr>()
        .unwrap_or_else(|_| cur.remote_ip());
      cur = Self::connect_direct(direct, peer_ip, &hop, auth).await?;
    }
    Ok(cur)
  }

  /// Handshakes over an already-connected `qio::tcp::TcpStream`.
  pub async fn connect_stream(
    stream: TcpStream,
    target: &SshTarget,
    auth: &SshAuthConfig,
  ) -> Result<Self> {
    let io_timeout = auth.effective_timeout();
    let mut transport = SshTransport::new(stream, auth.effective_rekey_byte_limit(), io_timeout)?;
    Self::finish_handshake(&mut transport, target, auth, io_timeout).await?;
    let (rx, tx, remote_ip, rekey) = transport.split();
    Ok(Self {
      rx,
      tx,
      remote_ip,
      rekey,
      io_timeout,
      next_chan_id: Cell::new(0),
    })
  }

  /// Handshakes over a pre-connected/tunneled `TcpStream` while preserving the logical target IP.
  pub async fn connect_stream_with_peer_ip(
    stream: TcpStream,
    peer_ip: IpAddr,
    target: &SshTarget,
    auth: &SshAuthConfig,
  ) -> Result<Self> {
    let io_timeout = auth.effective_timeout();
    let mut transport = SshTransport::from_stream(
      SshByteStream::Tcp(stream),
      peer_ip,
      auth.effective_rekey_byte_limit(),
      io_timeout,
    );
    Self::finish_handshake(&mut transport, target, auth, io_timeout).await?;
    let (rx, tx, remote_ip, rekey) = transport.split();
    Ok(Self {
      rx,
      tx,
      remote_ip,
      rekey,
      io_timeout,
      next_chan_id: Cell::new(0),
    })
  }

  async fn connect_direct(
    chan: SshExecChannel,
    peer_ip: IpAddr,
    target: &SshTarget,
    auth: &SshAuthConfig,
  ) -> Result<Self> {
    let io_timeout = auth.effective_timeout();
    let mut transport = SshTransport::from_stream(
      SshByteStream::Direct(chan),
      peer_ip,
      auth.effective_rekey_byte_limit(),
      io_timeout,
    );
    Self::finish_handshake(&mut transport, target, auth, io_timeout).await?;
    let (rx, tx, remote_ip, rekey) = transport.split();
    Ok(Self {
      rx,
      tx,
      remote_ip,
      rekey,
      io_timeout,
      next_chan_id: Cell::new(0),
    })
  }

  async fn finish_handshake(
    transport: &mut SshTransport,
    target: &SshTarget,
    auth: &SshAuthConfig,
    io_timeout: Duration,
  ) -> Result<()> {
    with_timeout(io_timeout, async {
      perform_kex(transport, target).await?;
      authenticate(transport, target, auth).await
    })
    .await
  }

  /// Number of RFC 4253 session key re-exchanges completed on this connection.
  #[must_use]
  pub fn rekey_cnt(&self) -> u32 {
    self.rekey.borrow().rekey_cnt
  }

  async fn open_channel_common(
    &self,
    chan_type: &str,
    dst_opt: Option<(&str, u16)>,
    reject_desc: &str,
  ) -> Result<(u32, u32, u32, u32)> {
    maybe_rekey_before_send(&self.rx, &self.tx, &self.rekey).await?;
    let local_id = self.next_chan_id.get();
    self.next_chan_id.set(local_id.wrapping_add(1));
    let mut open = SshBuf::with_msg(SSH_MSG_CHANNEL_OPEN);
    open.str(chan_type);
    open.u32(local_id);
    open.u32(INIT_WINDOW_BYTE);
    open.u32(MAX_PACKET_BYTE);
    if let Some((dst_host, dst_port)) = dst_opt {
      open.str(dst_host);
      open.u32(u32::from(dst_port));
      open.str("127.0.0.1");
      open.u32(0);
    }
    with_timeout(self.io_timeout, async {
      {
        let mut tx = self.tx.lock().await;
        tx.send_packet(open.as_slice()).await?;
      }
      loop {
        let pkt = recv_non_conn_packet(&self.rx, &self.tx).await?;
        match pkt.first().copied() {
          Some(SSH_MSG_CHANNEL_OPEN_CONFIRMATION) => {
            let mut r = SshReader::new(&pkt[1..]);
            if r.u32()? != local_id {
              continue;
            }
            let sender_id = r.u32()?;
            let init_win = r.u32()?;
            let max_pkt = r.u32()?;
            return Ok((local_id, sender_id, init_win, max_pkt.max(1024)));
          }
          Some(SSH_MSG_CHANNEL_OPEN_FAILURE) => {
            let mut r = SshReader::new(&pkt[1..]);
            if r.u32()? != local_id {
              continue;
            }
            let code = r.u32()?;
            let desc = r.str().unwrap_or(reject_desc).to_string();
            return Err(Error::ChannelRejected { code, desc });
          }
          _ => continue,
        }
      }
    })
    .await
  }

  fn build_channel_pair(
    &self,
    local_id: u32,
    remote_id: u32,
    remote_win: u32,
    remote_max_pkt: u32,
    state: Rc<RefCell<ChanState>>,
  ) -> (SshExecReader, SshExecWriter) {
    let reader = SshExecReader {
      rx: self.rx.clone(),
      tx: self.tx.clone(),
      rekey: Rc::clone(&self.rekey),
      remote_ip: self.remote_ip,
      local_id,
      remote_id,
      local_win: INIT_WINDOW_BYTE,
      state: Rc::clone(&state),
    };
    let writer = SshExecWriter {
      rx: self.rx.clone(),
      tx: self.tx.clone(),
      rekey: Rc::clone(&self.rekey),
      local_id,
      remote_id,
      remote_max_pkt,
      state,
    };
    let _ = remote_win;
    (reader, writer)
  }

  /// Opens an RFC 4254 §7.2 `"direct-tcpip"` forwarding channel towards `dst_host:dst_port`.
  pub async fn open_direct_tcpip(&self, dst_host: &str, dst_port: u16) -> Result<SshExecChannel> {
    let (local_id, remote_id, remote_win, remote_max_pkt) = self
      .open_channel_common(
        "direct-tcpip",
        Some((dst_host, dst_port)),
        "direct-tcpip rejected",
      )
      .await?;
    let state = Rc::new(RefCell::new(ChanState::new(remote_win)));
    let (reader, writer) =
      self.build_channel_pair(local_id, remote_id, remote_win, remote_max_pkt, state);
    Ok(SshExecChannel { reader, writer })
  }

  /// Resolved peer IP address of the underlying TCP connection.
  #[must_use]
  pub const fn remote_ip(&self) -> IpAddr {
    self.remote_ip
  }

  /// Opens an RFC 4254 `"session"` channel and executes `command` non-interactively via `"exec"`.
  pub async fn exec(&self, command: &str) -> Result<SshExecChannel> {
    let (local_id, remote_id, remote_win, remote_max_pkt) = self
      .open_channel_common("session", None, "channel open rejected")
      .await?;

    let state = Rc::new(RefCell::new(ChanState::new(remote_win)));
    with_timeout(self.io_timeout, async {
      maybe_rekey_before_send(&self.rx, &self.tx, &self.rekey).await?;
      let mut exec_req = SshBuf::with_msg(SSH_MSG_CHANNEL_REQUEST);
      exec_req.u32(remote_id);
      exec_req.str("exec");
      exec_req.bool(true);
      exec_req.str(command);
      {
        let mut tx = self.tx.lock().await;
        tx.send_packet(exec_req.as_slice()).await?;
      }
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
            if let Some(data) =
              dispatch_channel_pkt(&pkt, local_id, remote_id, &self.tx, &self.rekey, &state).await?
              && !data.is_empty()
            {
              state.borrow_mut().rx_buf.push_back(data);
            }
            if state.borrow().closed {
              break;
            }
          }
        }
      }
      Ok(())
    })
    .await?;

    let (reader, mut writer) =
      self.build_channel_pair(local_id, remote_id, remote_win, remote_max_pkt, state);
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
  rx_buf: VecDeque<Vec<u8>>,
  win_notify: Rc<Notify>,
}

impl ChanState {
  fn new(remote_win: u32) -> Self {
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

  fn wake_writers(&self) {
    self.win_notify.notify_waiter_li();
  }
}

struct WakeWritersOnDrop {
  state: Rc<RefCell<ChanState>>,
  rekey: Rc<RefCell<RekeyState>>,
}

impl Drop for WakeWritersOnDrop {
  fn drop(&mut self) {
    self.state.borrow().wake_writers();
    let st = self.rekey.borrow();
    if st.in_progress {
      st.done_notify.notify_waiter_li();
    }
  }
}

/// Receive half of an open SSH `"exec"` or `"direct-tcpip"` channel.
pub(crate) struct SshExecReader {
  rx: SshRxLock,
  tx: SshTxLock,
  rekey: Rc<RefCell<RekeyState>>,
  remote_ip: IpAddr,
  local_id: u32,
  remote_id: u32,
  local_win: u32,
  state: Rc<RefCell<ChanState>>,
}

/// Transmit half of an open SSH `"exec"` or `"direct-tcpip"` channel.
pub(crate) struct SshExecWriter {
  rx: SshRxLock,
  tx: SshTxLock,
  rekey: Rc<RefCell<RekeyState>>,
  local_id: u32,
  remote_id: u32,
  remote_max_pkt: u32,
  state: Rc<RefCell<ChanState>>,
}

impl SshExecReader {
  async fn credit_local_win(&mut self, len: usize) -> Result<()> {
    let n32 = u32::try_from(len).unwrap_or(0);
    self.local_win = self.local_win.saturating_sub(n32);
    if self.local_win < WINDOW_REPLENISH_AT {
      if self.rekey.borrow().in_progress {
        return Ok(());
      }
      let add = INIT_WINDOW_BYTE.saturating_sub(self.local_win);
      self.local_win = self.local_win.saturating_add(add);
      let mut adj = SshBuf::with_msg(SSH_MSG_CHANNEL_WINDOW_ADJUST);
      adj.u32(self.remote_id);
      adj.u32(add);
      let mut tx = self.tx.lock().await;
      tx.send_packet(adj.as_slice()).await?;
    }
    Ok(())
  }

  /// Reads the next chunk of remote stdout, returning `None` on EOF/close.
  pub(crate) async fn read_stdout_chunk(&mut self) -> Result<Option<Vec<u8>>> {
    let _wake = WakeWritersOnDrop {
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
    let _wake = WakeWritersOnDrop {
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
            if st.closed || st.remote_win > 0 || !self.rx.is_locked() {
              continue;
            }
            Rc::clone(&st.win_notify)
          };
          notify.notified().await;
        }
      }

      maybe_rekey_before_send(&self.rx, &self.tx, &self.rekey).await?;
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
    maybe_rekey_before_send(&self.rx, &self.tx, &self.rekey).await?;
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
    maybe_rekey_before_send(&self.rx, &self.tx, &self.rekey).await?;
    let mut msg = SshBuf::with_msg(SSH_MSG_CHANNEL_CLOSE);
    msg.u32(self.remote_id);
    let mut tx = self.tx.lock().await;
    tx.send_packet(msg.as_slice()).await
  }
}

/// Bidirectional stream over an open SSH `"exec"` or `"direct-tcpip"` channel.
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

async fn maybe_rekey_before_send(
  rx: &SshRxLock,
  tx: &SshTxLock,
  rekey: &Rc<RefCell<RekeyState>>,
) -> Result<()> {
  {
    let st = rekey.borrow();
    if st.failed {
      return Err(Error::Closed);
    }
    if !st.in_progress && !st.needs_rekey() {
      return Ok(());
    }
  }

  if !rekey.borrow().in_progress {
    if let Ok(mut rx_guard) = rx.try_lock() {
      let mut tx_guard = tx.lock().await;
      let run = {
        let st = rekey.borrow();
        if st.failed {
          return Err(Error::Closed);
        }
        !st.in_progress && st.needs_rekey()
      };
      if run {
        return perform_rekey(&mut rx_guard, &mut tx_guard, None).await;
      }
    } else {
      let mut tx_guard = tx.lock().await;
      let send_kex = {
        let mut st = rekey.borrow_mut();
        if st.failed {
          return Err(Error::Closed);
        }
        if !st.in_progress && st.needs_rekey() {
          let client_kex = build_kex_init()?;
          st.pending_client_kex = Some(client_kex.clone());
          st.in_progress = true;
          Some(client_kex)
        } else {
          None
        }
      };
      if let Some(pkt) = send_kex {
        tx_guard.send_packet(&pkt).await?;
      }
    }
  }

  while rekey.borrow().in_progress {
    if rekey.borrow().failed {
      return Err(Error::Closed);
    }
    if let Ok(mut rx_guard) = rx.try_lock() {
      let mut tx_guard = tx.lock().await;
      if rekey.borrow().in_progress {
        perform_rekey(&mut rx_guard, &mut tx_guard, None).await?;
      }
      break;
    }
    let notify = Rc::clone(&rekey.borrow().done_notify);
    notify.notified().await;
  }

  if rekey.borrow().failed {
    return Err(Error::Closed);
  }
  Ok(())
}

async fn dispatch_channel_pkt(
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

async fn recv_non_conn_packet(rx: &SshRxLock, tx: &SshTxLock) -> Result<Vec<u8>> {
  let mut rx_guard = rx.lock().await;
  recv_non_conn_packet_locked(&mut rx_guard, tx).await
}

async fn recv_non_conn_packet_locked(rx_guard: &mut SshRx, tx: &SshTxLock) -> Result<Vec<u8>> {
  loop {
    let start_rekey = {
      let st = rx_guard.rekey.borrow();
      if st.failed {
        return Err(Error::Closed);
      }
      !st.in_progress && rx_guard.pending_rx.is_empty() && st.needs_rekey()
    };
    if start_rekey {
      let mut tx_guard = tx.lock().await;
      perform_rekey(rx_guard, &mut tx_guard, None).await?;
      continue;
    }

    let in_rekey = rx_guard.rekey.borrow().in_progress;
    let pkt = if in_rekey {
      rx_guard.recv_packet_raw().await?
    } else {
      rx_guard.recv_packet().await?
    };

    if pkt.first().copied() == Some(SSH_MSG_KEXINIT) {
      let mut tx_guard = tx.lock().await;
      perform_rekey(rx_guard, &mut tx_guard, Some(pkt)).await?;
      continue;
    }

    if in_rekey {
      match pkt.first().copied() {
        Some(SSH_MSG_DISCONNECT) => return Err(Error::Closed),
        Some(SSH_MSG_IGNORE | SSH_MSG_DEBUG | SSH_MSG_EXT_INFO) => continue,
        Some(_) => {
          rx_guard.pending_rx.push_back(pkt);
          continue;
        }
        None => return Err(Error::Protocol("empty ssh payload".into())),
      }
    }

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
