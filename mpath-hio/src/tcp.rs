//! Length-prefixed TCP carrier implementing [`mpath_link::AsyncLink`] over
//! `hio::tcp::TcpStream` with `LinkCaps::RELIABLE_STREAM`.

use std::{
  cell::{Cell, RefCell},
  io::{Error as IoError, ErrorKind},
  net::SocketAddr,
  result::Result as StdResult,
  time::Duration,
};

use bytes::{Buf, BytesMut};
use hio::{
  Either,
  buf::{AsyncReadRent, IoBuf, IoBufMut, IoPair, WriteRentExt},
  current_net_core,
  net::{Domain, SockCfg},
  select,
  tcp::{
    OwnedReadHalf, OwnedWriteHalf, TcpError as HioTcpError, TcpListener as HioTcpListener, TcpSock,
    TcpStream,
  },
  time::{sleep, timeout},
};
use mpath_link::{
  AsyncLink, Error as LinkError, LinkAddr, LinkCaps, LinkId, LinkMeta, OwnedBuf,
  Result as LinkResult, RxMeta,
};
use thiserror::Error as ThisError;

use crate::bytes_buf::BytesBufMut;

const TCP_MTU_HINT: u16 = 1460;
const TCP_RX_BUF_CAP: usize = 64 * 1024;
const TCP_RX_MIN_CAP: usize = 4 * 1024;
/// Lower bound of the simultaneous-open connect retry gap.
const SIM_RETRY_MIN_MS: u64 = 30;
/// Retry gap step.
const SIM_RETRY_STEP_MS: u64 = 10;
/// Retry gap variants; `MIN + (CNT - 1) * STEP` caps at 80 ms.
const SIM_RETRY_STEP_CNT: u64 = 6;
/// Per-attempt cap so a hanging SYN does not block the retry loop.
const SIM_ATTEMPT_TIMEOUT: Duration = Duration::from_millis(300);

/// Failure binding or upgrading a TCP link.
#[derive(ThisError, Debug)]
pub enum TcpError {
  #[error(transparent)]
  Io(#[from] IoError),
  #[error(transparent)]
  Link(#[from] LinkError),
  #[error("tcp simultaneous open timed out")]
  Timeout,
}

impl From<hio::IoError> for TcpError {
  fn from(err: hio::IoError) -> Self {
    Self::Io(IoError::from(err))
  }
}

impl From<HioTcpError> for TcpError {
  fn from(err: HioTcpError) -> Self {
    Self::Io(IoError::from(err))
  }
}

pub type TcpResult<T> = StdResult<T, TcpError>;

/// Framed `[u16_be len | payload]` TCP carrier declaring [`LinkCaps::RELIABLE_STREAM`].
pub struct TcpLink {
  rd: OwnedReadHalf,
  wr: OwnedWriteHalf,
  remote: LinkAddr,
  meta: LinkMeta,
  /// Fallback length prefix reused only when a caller buffer lacks 2-byte headroom/capacity.
  hdr_tx: RefCell<Option<Box<[u8; 2]>>>,
  /// Buffered RX stream filled directly via [`BytesBufMut`] so frames split out via `BytesMut`.
  rx_buf: RefCell<Option<BytesMut>>,
  rx_closed: Cell<bool>,
  rx_scratch: RefCell<Option<BytesBufMut>>,
}

impl TcpLink {
  /// Wraps a connected `hio::tcp::TcpStream` with explicit [`LinkId`].
  pub fn from_stream(stream: TcpStream, id: LinkId) -> TcpResult<Self> {
    stream.set_nodelay(true)?;
    let local_sa = stream.local_addr()?;
    let remote_sa = stream.peer_addr()?;
    let local = LinkAddr::from_tcp_addr(local_sa);
    let remote = LinkAddr::from_tcp_addr(remote_sa);
    let meta = LinkMeta {
      id,
      kind: local.kind,
      caps: LinkCaps::RELIABLE_STREAM,
      mtu: TCP_MTU_HINT,
      gso_max_seg: 1,
      local,
    };
    let (rd, wr) = stream.into_split();
    Ok(Self {
      rd,
      wr,
      remote,
      meta,
      hdr_tx: RefCell::new(None),
      rx_buf: RefCell::new(Some(BytesMut::with_capacity(TCP_RX_BUF_CAP))),
      rx_closed: Cell::new(false),
      rx_scratch: RefCell::new(Some(BytesBufMut::with_cap(TCP_RX_BUF_CAP))),
    })
  }

  /// Connects cleanly to `remote`.
  pub async fn connect(remote: SocketAddr, id: LinkId) -> TcpResult<Self> {
    let opt = SockCfg::new().with_nodelay(true);
    let stream = TcpSock::with_opt(current_net_core(), Domain::from_addr(remote), opt)
      .connect(remote)
      .await?;
    Self::from_stream(stream, id)
  }

  /// Connects using `SO_REUSEADDR`/`SO_REUSEPORT` bound to `local` for TCP simultaneous open.
  pub async fn connect_reuse(local: SocketAddr, remote: SocketAddr, id: LinkId) -> TcpResult<Self> {
    let opt = SockCfg::new()
      .with_reuse_addr(true)
      .with_reuse_port(true)
      .with_nodelay(true);
    let stream = TcpSock::with_opt(current_net_core(), Domain::from_addr(local), opt)
      .bind(local)?
      .connect(remote)
      .await?;
    Self::from_stream(stream, id)
  }

  /// Performs TCP simultaneous open between `local` and `remote`.
  ///
  /// A reusable listener on `local` races an outgoing retry loop from the same
  /// port; whichever side completes first yields the connected link.
  pub async fn sim_open_reuse(
    local: SocketAddr,
    remote: SocketAddr,
    id: LinkId,
    dur: Duration,
  ) -> TcpResult<Self> {
    let listener = HioTcpListener::bind_reused(current_net_core(), local)?;
    let actual_local = listener.local_addr()?;
    let accept_fut = async {
      let (stream, _peer) = listener.accept().await?;
      Self::from_stream(stream, id)
    };
    let connect_fut = async {
      let mut attempt = 0u64;
      loop {
        match timeout(
          SIM_ATTEMPT_TIMEOUT,
          Self::connect_reuse(actual_local, remote, id),
        )
        .await
        {
          Ok(Ok(link)) => return Ok(link),
          Ok(Err(_)) | Err(_) => {
            let gap = SIM_RETRY_MIN_MS + (attempt % SIM_RETRY_STEP_CNT) * SIM_RETRY_STEP_MS;
            attempt = attempt.wrapping_add(1);
            sleep(Duration::from_millis(gap)).await;
          }
        }
      }
    };
    match timeout(dur, select(accept_fut, connect_fut)).await {
      Ok(Either::Left(res) | Either::Right(res)) => res,
      Err(_) => Err(TcpError::Timeout),
    }
  }

  /// Link metadata (`LinkCaps::RELIABLE_STREAM`, TCP kind, local address).
  #[must_use]
  pub const fn meta(&self) -> &LinkMeta {
    &self.meta
  }

  /// Peer address of this connected TCP stream.
  #[must_use]
  pub const fn remote_addr(&self) -> &LinkAddr {
    &self.remote
  }

  /// Receives one framed payload directly into an owned mutable `BytesMut` chunk
  /// split from the `BytesBufMut` read buffer (zero-copy when unfragmented).
  pub async fn recv_frame_bytes_mut(&self) -> LinkResult<BytesMut> {
    if self.rx_closed.get() {
      return Err(LinkError::Closed);
    }
    let mut rd = &self.rd;
    loop {
      let frame_res = {
        let mut slot = self.rx_buf.borrow_mut();
        let buf = slot.get_or_insert_with(|| BytesMut::with_capacity(TCP_RX_BUF_CAP));
        if buf.len() >= 2 {
          let frame_len = usize::from(u16::from_be_bytes([buf[0], buf[1]]));
          if frame_len == 0 {
            self.rx_closed.set(true);
            Some(Err(LinkError::Io(IoError::new(
              ErrorKind::InvalidData,
              "zero-length TCP frame",
            ))))
          } else if buf.len() >= 2 + frame_len {
            buf.advance(2);
            Some(Ok(buf.split_to(frame_len)))
          } else {
            None
          }
        } else {
          None
        }
      };
      if let Some(res) = frame_res {
        return res;
      }

      let taken = self.rx_buf.borrow_mut().take().unwrap_or_default();
      if taken.is_empty() {
        let fresh = if taken.capacity() >= TCP_RX_MIN_CAP {
          taken
        } else {
          BytesMut::with_capacity(TCP_RX_BUF_CAP)
        };
        let (res, ret) = AsyncReadRent::read(&mut rd, BytesBufMut::new(fresh)).await;
        *self.rx_buf.borrow_mut() = Some(ret.into_inner());
        match res {
          Ok(0) => {
            self.rx_closed.set(true);
            return Err(LinkError::Closed);
          }
          Ok(_) => continue,
          Err(err) => {
            let link_err = closed_or_io(err);
            if matches!(link_err, LinkError::Closed) {
              self.rx_closed.set(true);
            }
            return Err(link_err);
          }
        }
      }

      *self.rx_buf.borrow_mut() = Some(taken);
      let chunk = self
        .rx_scratch
        .borrow_mut()
        .take()
        .unwrap_or_else(|| BytesBufMut::with_cap(TCP_RX_BUF_CAP));
      let (res, chunk) = AsyncReadRent::read(&mut rd, chunk).await;
      let read_res = match res {
        Ok(0) => {
          self.rx_closed.set(true);
          Err(LinkError::Closed)
        }
        Ok(n) => {
          if let Some(buf) = self.rx_buf.borrow_mut().as_mut() {
            let slice = chunk.as_inner();
            buf.extend_from_slice(&slice[..n.min(slice.len())]);
          }
          Ok(())
        }
        Err(err) => {
          let link_err = closed_or_io(err);
          if matches!(link_err, LinkError::Closed) {
            self.rx_closed.set(true);
          }
          Err(link_err)
        }
      };
      *self.rx_scratch.borrow_mut() = Some(chunk);
      read_res?;
    }
  }
}

impl<B> AsyncLink<B> for TcpLink
where
  B: OwnedBuf + IoBuf + IoBufMut,
{
  fn meta(&self) -> &LinkMeta {
    &self.meta
  }

  #[inline]
  fn tx_headroom(&self) -> usize {
    2
  }

  async fn send_to(&self, _dst: &LinkAddr, mut buf: B) -> (LinkResult<usize>, B) {
    let len = buf.as_slice().len();
    let Ok(frame_len) = u16::try_from(len) else {
      return (
        Err(LinkError::MsgTooLarge {
          max: usize::from(u16::MAX),
          got: len,
        }),
        buf,
      );
    };
    if len == 0 {
      return (Ok(0), buf);
    }
    let hdr_be = frame_len.to_be_bytes();
    if buf.prepend(&hdr_be) {
      let mut wr = &self.wr;
      let (res, mut buf) = wr.write_all(buf).await;
      buf.advance(2);
      return match res {
        Ok(()) => (Ok(len), buf),
        Err(err) => (Err(LinkError::Io(IoError::from(err))), buf),
      };
    }
    let mut hdr = self
      .hdr_tx
      .borrow_mut()
      .take()
      .unwrap_or_else(|| Box::new([0u8; 2]));
    *hdr = hdr_be;
    let mut wr = &self.wr;
    let (res, _, pair) = wr.write_vec_all(IoPair(hdr, buf)).await;
    let (hdr, buf) = pair.into_inner();
    *self.hdr_tx.borrow_mut() = Some(hdr);
    match res {
      Ok(()) => (Ok(len), buf),
      Err(err) => (Err(LinkError::Io(IoError::from(err))), buf),
    }
  }

  async fn recv_from(&self, mut buf: B) -> (LinkResult<(usize, LinkAddr)>, B) {
    match self.recv_frame_bytes_mut().await {
      Ok(frame) => {
        let frame_len = frame.len();
        OwnedBuf::clear(&mut buf);
        if !buf.ensure_cap(frame_len) || !buf.try_copy_from(&frame) {
          self.rx_closed.set(true);
          return (
            Err(LinkError::MsgTooLarge {
              max: buf.capacity(),
              got: frame_len,
            }),
            buf,
          );
        }
        (Ok((frame_len, self.remote)), buf)
      }
      Err(err) => (Err(err), buf),
    }
  }

  async fn recv_meta_bytes(&self, mut buf: BytesMut) -> (LinkResult<RxMeta>, BytesMut) {
    match self.recv_frame_bytes_mut().await {
      Ok(frame) => {
        let len = frame.len();
        if buf.capacity() >= len {
          buf.clear();
          buf.extend_from_slice(&frame);
          (Ok(RxMeta::plain(len, self.remote, 0, 0)), buf)
        } else {
          (Ok(RxMeta::plain(len, self.remote, 0, 0)), frame)
        }
      }
      Err(err) => (Err(err), buf),
    }
  }
}

/// Maps an end-of-stream failure to [`LinkError::Closed`] and any other failure to I/O.
fn closed_or_io(err: hio::IoError) -> LinkError {
  let err = IoError::from(err);
  if err.kind() == ErrorKind::UnexpectedEof {
    LinkError::Closed
  } else {
    LinkError::Io(err)
  }
}

/// Asynchronous TCP listener producing framed [`TcpLink`] connections.
pub struct TcpListener {
  listener: HioTcpListener,
  local: LinkAddr,
}

impl TcpListener {
  pub async fn bind(addr: SocketAddr) -> TcpResult<Self> {
    let listener = HioTcpListener::bind(current_net_core(), addr)?;
    let local = LinkAddr::from_tcp_addr(listener.local_addr()?);
    Ok(Self { listener, local })
  }

  #[must_use]
  pub const fn local_addr(&self) -> &LinkAddr {
    &self.local
  }

  pub async fn accept(&self, id: LinkId) -> TcpResult<TcpLink> {
    let (stream, _peer) = self.listener.accept().await?;
    TcpLink::from_stream(stream, id)
  }
}
