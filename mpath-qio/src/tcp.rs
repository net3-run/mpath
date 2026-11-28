//! Length-prefixed TCP carrier implementing [`mpath_link::AsyncLink`] over
//! `qio::tcp::TcpStream` with `LinkCaps::RELIABLE_STREAM`.

use std::{
  cell::{Cell, RefCell},
  io::{Error as IoError, ErrorKind},
  net::SocketAddr,
  result::Result as StdResult,
  time::Duration,
};

use mpath_link::{
  AsyncLink, Error as LinkError, LinkAddr, LinkCaps, LinkId, LinkMeta, OwnedBuf,
  Result as LinkResult,
};
use qio::{
  Either,
  buf::{AsyncReadRent, IoBuf, IoBufMut, IoPair, LocalBufMut, WriteRentExt},
  net::{Domain, SockOpt, current_net_core},
  select,
  tcp::{
    OwnedReadHalf, OwnedWriteHalf, TcpError as QioTcpError, TcpListener as QioTcpListener, TcpSock,
    TcpStream,
  },
  time::{sleep, timeout},
};
use thiserror::Error as ThisError;

const TCP_MTU_HINT: u16 = 1460;
const TCP_RX_BUF_CAP: usize = 16 * 1024;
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

impl From<qio::IoError> for TcpError {
  fn from(err: qio::IoError) -> Self {
    Self::Io(IoError::from(err))
  }
}

impl From<QioTcpError> for TcpError {
  fn from(err: QioTcpError) -> Self {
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
  /// Reused length prefix of the send direction, so steady-state sends allocate nothing.
  hdr_tx: RefCell<Option<Box<[u8; 2]>>>,
  /// Buffered RX stream read-ahead so packed TCP frames avoid per-header syscalls.
  rx_buf: RefCell<Vec<u8>>,
  rx_off: Cell<usize>,
  rx_closed: Cell<bool>,
  rx_scratch: RefCell<Option<LocalBufMut>>,
}

impl TcpLink {
  /// Wraps a connected `qio::tcp::TcpStream` with explicit [`LinkId`].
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
      rx_buf: RefCell::new(Vec::with_capacity(TCP_RX_BUF_CAP)),
      rx_off: Cell::new(0),
      rx_closed: Cell::new(false),
      rx_scratch: RefCell::new(Some(LocalBufMut::with_cap(TCP_RX_BUF_CAP))),
    })
  }

  /// Connects cleanly to `remote`.
  pub async fn connect(remote: SocketAddr, id: LinkId) -> TcpResult<Self> {
    let opt = SockOpt::new().with_nodelay(true);
    let stream = TcpSock::with_opt(current_net_core(), Domain::from_addr(remote), opt)
      .connect(remote)
      .await?;
    Self::from_stream(stream, id)
  }

  /// Connects using `SO_REUSEADDR`/`SO_REUSEPORT` bound to `local` for TCP simultaneous open.
  pub async fn connect_reuse(local: SocketAddr, remote: SocketAddr, id: LinkId) -> TcpResult<Self> {
    let opt = SockOpt::new()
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
    let listener = QioTcpListener::bind_reused(current_net_core(), local)?;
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
}

impl<B> AsyncLink<B> for TcpLink
where
  B: OwnedBuf + IoBuf + IoBufMut,
{
  fn meta(&self) -> &LinkMeta {
    &self.meta
  }

  async fn send_to(&self, _dst: &LinkAddr, buf: B) -> (LinkResult<usize>, B) {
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
    let mut hdr = self
      .hdr_tx
      .borrow_mut()
      .take()
      .unwrap_or_else(|| Box::new([0u8; 2]));
    *hdr = frame_len.to_be_bytes();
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
    if self.rx_closed.get() {
      return (Err(LinkError::Closed), buf);
    }
    let mut rd = &self.rd;
    loop {
      let frame_res = {
        let mut rx_buf = self.rx_buf.borrow_mut();
        let off = self.rx_off.get();
        let avail = rx_buf.len().saturating_sub(off);
        if avail >= 2 {
          let frame_len = usize::from(u16::from_be_bytes([rx_buf[off], rx_buf[off + 1]]));
          if frame_len == 0 {
            self.rx_closed.set(true);
            Some(Err(LinkError::Io(IoError::new(
              ErrorKind::InvalidData,
              "zero-length TCP frame",
            ))))
          } else if avail >= 2 + frame_len {
            OwnedBuf::clear(&mut buf);
            if !buf.ensure_cap(frame_len) {
              self.rx_closed.set(true);
              Some(Err(LinkError::MsgTooLarge {
                max: buf.capacity(),
                got: frame_len,
              }))
            } else if buf.try_copy_from(&rx_buf[off + 2..off + 2 + frame_len]) {
              let next_off = off + 2 + frame_len;
              if next_off >= rx_buf.len() {
                rx_buf.clear();
                self.rx_off.set(0);
              } else {
                self.rx_off.set(next_off);
              }
              Some(Ok((frame_len, self.remote)))
            } else {
              self.rx_closed.set(true);
              Some(Err(LinkError::MsgTooLarge {
                max: buf.capacity(),
                got: frame_len,
              }))
            }
          } else {
            None
          }
        } else {
          None
        }
      };
      if let Some(res) = frame_res {
        return (res, buf);
      }
      let off = self.rx_off.get();
      if off > 0 {
        let mut rx_buf = self.rx_buf.borrow_mut();
        let avail = rx_buf.len().saturating_sub(off);
        rx_buf.copy_within(off.., 0);
        rx_buf.truncate(avail);
        self.rx_off.set(0);
      }

      let chunk = self
        .rx_scratch
        .borrow_mut()
        .take()
        .unwrap_or_else(|| LocalBufMut::with_cap(TCP_RX_BUF_CAP));
      let (res, chunk) = AsyncReadRent::read(&mut rd, chunk).await;
      let read_res = match res {
        Ok(0) => {
          self.rx_closed.set(true);
          Err(LinkError::Closed)
        }
        Ok(n) => {
          self
            .rx_buf
            .borrow_mut()
            .extend_from_slice(&chunk.as_slice()[..n]);
          Ok(())
        }
        Err(err) => Err(closed_or_io(err)),
      };
      *self.rx_scratch.borrow_mut() = Some(chunk);
      if let Err(err) = read_res {
        return (Err(err), buf);
      }
    }
  }
}

/// Maps an end-of-stream failure to [`LinkError::Closed`] and any other failure to I/O.
fn closed_or_io(err: qio::IoError) -> LinkError {
  let err = IoError::from(err);
  if err.kind() == ErrorKind::UnexpectedEof {
    LinkError::Closed
  } else {
    LinkError::Io(err)
  }
}

/// Asynchronous TCP listener producing framed [`TcpLink`] connections.
pub struct TcpListener {
  listener: QioTcpListener,
  local: LinkAddr,
}

impl TcpListener {
  pub async fn bind(addr: SocketAddr) -> TcpResult<Self> {
    let listener = QioTcpListener::bind(current_net_core(), addr)?;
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
