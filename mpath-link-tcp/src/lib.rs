#![cfg_attr(docsrs, feature(doc_cfg))]

//! Length-prefixed TCP carrier implementing [`mpath_link::AsyncLink`] over
//! `qio::tcp::TcpStream` with `LinkCaps::RELIABLE_STREAM`.

use std::{
  cell::RefCell,
  io::{Error as IoError, ErrorKind},
  net::SocketAddr,
  result::Result as StdResult,
};

use mpath_link::{
  AsyncLink, Error as LinkError, LinkAddr, LinkCaps, LinkId, LinkMeta, OwnedBuf,
  Result as LinkResult,
};
use qio::{
  buf::{IoBuf, IoBufMut, IoBufMutExt, IoPair, ReadRentExt, WriteRentExt},
  net::{Domain, SockOpt, current_net_core},
  tcp::{OwnedReadHalf, OwnedWriteHalf, TcpListener as QioTcpListener, TcpSock, TcpStream},
};
use thiserror::Error as ThisError;

const TCP_MTU_HINT: u16 = 1460;

/// Failure binding or upgrading a TCP link.
#[derive(ThisError, Debug)]
pub enum Error {
  #[error(transparent)]
  Io(#[from] IoError),
  #[error(transparent)]
  Link(#[from] LinkError),
}

impl From<qio::IoError> for Error {
  fn from(err: qio::IoError) -> Self {
    Self::Io(IoError::from(err))
  }
}

pub type Result<T> = StdResult<T, Error>;

/// Framed `[u16_be len | payload]` TCP carrier declaring [`LinkCaps::RELIABLE_STREAM`].
pub struct TcpLink {
  rd: OwnedReadHalf,
  wr: OwnedWriteHalf,
  remote: LinkAddr,
  meta: LinkMeta,
  /// Reused length prefix of the send direction, so steady-state sends allocate nothing.
  hdr_tx: RefCell<Option<Box<[u8; 2]>>>,
  /// Reused length prefix of the receive direction, so steady-state receives allocate nothing.
  hdr_rx: RefCell<Option<Box<[u8; 2]>>>,
}

impl TcpLink {
  /// Wraps a connected `qio::tcp::TcpStream` with explicit [`LinkId`].
  pub fn from_stream(stream: TcpStream, id: LinkId) -> Result<Self> {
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
      hdr_rx: RefCell::new(None),
    })
  }

  /// Connects cleanly to `remote`.
  pub async fn connect(remote: SocketAddr, id: LinkId) -> Result<Self> {
    let opt = SockOpt::new().with_nodelay(true);
    let stream = TcpSock::with_opt(current_net_core(), Domain::from_addr(remote), opt)
      .connect(remote)
      .await?;
    Self::from_stream(stream, id)
  }

  /// Connects using `SO_REUSEADDR`/`SO_REUSEPORT` bound to `local` for TCP simultaneous open.
  pub async fn connect_reuse(local: SocketAddr, remote: SocketAddr, id: LinkId) -> Result<Self> {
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
    let (res, pair) = wr.write_vec_all(IoPair(hdr, buf)).await;
    let (hdr, buf) = pair.into_inner();
    *self.hdr_tx.borrow_mut() = Some(hdr);
    match res {
      Ok(()) => (Ok(len), buf),
      Err(err) => (Err(LinkError::Io(IoError::from(err))), buf),
    }
  }

  async fn recv_from(&self, mut buf: B) -> (LinkResult<(usize, LinkAddr)>, B) {
    let mut rd = &self.rd;
    let hdr = self
      .hdr_rx
      .borrow_mut()
      .take()
      .unwrap_or_else(|| Box::new([0u8; 2]));
    let (res, hdr) = rd.read_exact(hdr).await;
    if let Err(err) = res {
      *self.hdr_rx.borrow_mut() = Some(hdr);
      return (Err(closed_or_io(err)), buf);
    }
    let frame_len = usize::from(u16::from_be_bytes(*hdr));
    *self.hdr_rx.borrow_mut() = Some(hdr);
    OwnedBuf::clear(&mut buf);
    if frame_len == 0 {
      return (
        Err(LinkError::Io(IoError::new(
          ErrorKind::InvalidData,
          "zero-length TCP frame",
        ))),
        buf,
      );
    }
    if !buf.ensure_cap(frame_len) {
      return (
        Err(LinkError::MsgTooLarge {
          max: buf.capacity(),
          got: frame_len,
        }),
        buf,
      );
    }
    let slice = buf.slice_mut(0..frame_len);
    let (res, slice) = rd.read_exact(slice).await;
    let buf = slice.into_inner();
    if let Err(err) = res {
      return (Err(closed_or_io(err)), buf);
    }
    (Ok((frame_len, self.remote)), buf)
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
  pub async fn bind(addr: SocketAddr) -> Result<Self> {
    let listener = QioTcpListener::bind(current_net_core(), addr)?;
    let local = LinkAddr::from_tcp_addr(listener.local_addr()?);
    Ok(Self { listener, local })
  }

  #[must_use]
  pub const fn local_addr(&self) -> &LinkAddr {
    &self.local
  }

  pub async fn accept(&self, id: LinkId) -> Result<TcpLink> {
    let (stream, _peer) = self.listener.accept().await?;
    stream.set_nodelay(true)?;
    TcpLink::from_stream(stream, id)
  }
}
