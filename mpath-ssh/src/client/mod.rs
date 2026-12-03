use std::{
  cell::{Cell, RefCell},
  net::IpAddr,
  rc::Rc,
  time::Duration,
};

use hio::tcp::TcpStream;

use crate::{
  Error, Result,
  auth::{SshAuthConfig, authenticate},
  config::{SshTarget, load_ssh_config_cached_async},
  kex::perform_kex,
  transport::{RekeyState, SshByteStream, SshRxLock, SshTransport, SshTxLock},
  wire::{SshBuf, SshReader},
};

mod channel;
mod connect;
mod jump;
mod packet;

pub use channel::SshExecChannel;
pub(crate) use channel::{ChanState, SshExecReader, SshExecWriter, dispatch_channel_pkt};
use connect::{connect_tcp, with_timeout};
use jump::build_jump_chain;
#[cfg(feature = "test-util")]
pub use jump::expand_proxy_jump_chain;
pub(crate) use packet::{maybe_rekey_before_send, recv_non_conn_packet};

pub(crate) const SSH_MSG_DISCONNECT: u8 = 1;
pub(crate) const SSH_MSG_IGNORE: u8 = 2;
pub(crate) const SSH_MSG_DEBUG: u8 = 4;
pub(crate) const SSH_MSG_EXT_INFO: u8 = 7;
pub(crate) const SSH_MSG_GLOBAL_REQUEST: u8 = 80;
pub(crate) const SSH_MSG_REQUEST_FAILURE: u8 = 82;
pub(crate) const SSH_MSG_CHANNEL_OPEN: u8 = 90;
pub(crate) const SSH_MSG_CHANNEL_OPEN_CONFIRMATION: u8 = 91;
pub(crate) const SSH_MSG_CHANNEL_OPEN_FAILURE: u8 = 92;
pub(crate) const SSH_MSG_CHANNEL_WINDOW_ADJUST: u8 = 93;
pub(crate) const SSH_MSG_CHANNEL_DATA: u8 = 94;
pub(crate) const SSH_MSG_CHANNEL_EXTENDED_DATA: u8 = 95;
pub(crate) const SSH_MSG_CHANNEL_EOF: u8 = 96;
pub(crate) const SSH_MSG_CHANNEL_CLOSE: u8 = 97;
pub(crate) const SSH_MSG_CHANNEL_REQUEST: u8 = 98;
pub(crate) const SSH_MSG_CHANNEL_SUCCESS: u8 = 99;
pub(crate) const SSH_MSG_CHANNEL_FAILURE: u8 = 100;

pub(crate) const INIT_WINDOW_BYTE: u32 = 2 * 1024 * 1024;
pub(crate) const WINDOW_REPLENISH_AT: u32 = 1024 * 1024;
pub(crate) const MAX_PACKET_BYTE: u32 = 32 * 1024;
pub(crate) const MAX_STDERR_LEN: usize = 16 * 1024;

/// Authenticated `hio` SSHv2 client capable of opening exec and forwarding channels.
pub struct SshClient {
  rx: SshRxLock,
  tx: SshTxLock,
  remote_ip: IpAddr,
  rekey: Rc<RefCell<RekeyState>>,
  io_timeout: Duration,
  next_chan_id: Cell<u32>,
}

impl SshClient {
  /// Connects over `hio::tcp::TcpStream` (honoring any `ProxyJump` hops iteratively over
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

  /// Handshakes over an already-connected `hio::tcp::TcpStream`.
  pub async fn connect_stream(
    stream: TcpStream,
    target: &SshTarget,
    auth: &SshAuthConfig,
  ) -> Result<Self> {
    let io_timeout = auth.effective_timeout();
    let transport = SshTransport::new(
      stream,
      auth.effective_rekey_byte_limit(),
      auth.effective_rekey_time_limit(),
      io_timeout,
    )?;
    Self::connect_transport(transport, target, auth, io_timeout).await
  }

  /// Handshakes over a pre-connected/tunneled `TcpStream` while preserving the logical target IP.
  pub async fn connect_stream_with_peer_ip(
    stream: TcpStream,
    peer_ip: IpAddr,
    target: &SshTarget,
    auth: &SshAuthConfig,
  ) -> Result<Self> {
    Self::connect_byte_stream(SshByteStream::Tcp(stream), peer_ip, target, auth).await
  }

  async fn connect_byte_stream(
    stream: SshByteStream,
    peer_ip: IpAddr,
    target: &SshTarget,
    auth: &SshAuthConfig,
  ) -> Result<Self> {
    let io_timeout = auth.effective_timeout();
    let transport = SshTransport::from_stream(
      stream,
      peer_ip,
      auth.effective_rekey_byte_limit(),
      auth.effective_rekey_time_limit(),
      io_timeout,
    );
    Self::connect_transport(transport, target, auth, io_timeout).await
  }

  async fn connect_direct(
    chan: SshExecChannel,
    peer_ip: IpAddr,
    target: &SshTarget,
    auth: &SshAuthConfig,
  ) -> Result<Self> {
    Self::connect_byte_stream(SshByteStream::Direct(chan), peer_ip, target, auth).await
  }

  async fn connect_transport(
    mut transport: SshTransport,
    target: &SshTarget,
    auth: &SshAuthConfig,
    io_timeout: Duration,
  ) -> Result<Self> {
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
    with_timeout(self.io_timeout, async {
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
    let (reader, writer) = self.build_channel_pair(local_id, remote_id, remote_max_pkt, state);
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

    let (reader, mut writer) = self.build_channel_pair(local_id, remote_id, remote_max_pkt, state);
    if writer.state.borrow().closed {
      let _ = writer.close().await;
    }
    Ok(SshExecChannel { reader, writer })
  }
}
