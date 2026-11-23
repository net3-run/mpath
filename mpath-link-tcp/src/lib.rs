#![cfg_attr(docsrs, feature(doc_cfg))]

//! Length-prefixed TCP carrier implementing [`mpath_link::AsyncLink`] over
//! `compio::net::TcpStream` with `LinkCaps::RELIABLE_STREAM`.

use std::{
  io::{Error as IoError, ErrorKind},
  net::SocketAddr,
  result::Result as StdResult,
};

use compio::{
  buf::{BufResult, IntoInner, IoBuf, IoBufMut, SetLen},
  io::{AsyncReadExt, AsyncWriteExt},
  net::{TcpListener, TcpSocket, TcpStream},
};
use mpath_link::{
  AsyncLink, Error as LinkError, LinkAddr, LinkCaps, LinkId, LinkMeta, OwnedBuf,
  Result as LinkResult,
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

pub type Result<T> = StdResult<T, Error>;

/// Framed `[u16_be len | payload]` TCP carrier declaring [`LinkCaps::RELIABLE_STREAM`].
pub struct CompioTcpLink {
  rd: TcpStream,
  wr: TcpStream,
  remote: LinkAddr,
  meta: LinkMeta,
}

impl CompioTcpLink {
  /// Wraps a connected `compio::net::TcpStream` with explicit [`LinkId`].
  pub fn from_stream(stream: TcpStream, id: LinkId) -> Result<Self> {
    let _ = stream.set_nodelay(true);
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
    })
  }

  /// Connects cleanly to `remote`.
  pub async fn connect(remote: SocketAddr, id: LinkId) -> Result<Self> {
    let stream = TcpStream::connect(remote).await?;
    Self::from_stream(stream, id)
  }

  /// Connects using `SO_REUSEADDR`/`SO_REUSEPORT` bound to `local` for TCP simultaneous open.
  pub async fn connect_reuse(local: SocketAddr, remote: SocketAddr, id: LinkId) -> Result<Self> {
    let sock = if remote.is_ipv6() {
      TcpSocket::new_v6().await?
    } else {
      TcpSocket::new_v4().await?
    };
    sock.set_reuseaddr(true)?;
    #[cfg(all(
      unix,
      not(target_os = "solaris"),
      not(target_os = "illumos"),
      not(target_os = "cygwin"),
    ))]
    sock.set_reuseport(true)?;
    let _ = sock.set_nodelay(true);
    sock.bind(local).await?;
    let stream = sock.connect(remote).await?;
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

impl<B> AsyncLink<B> for CompioTcpLink
where
  B: OwnedBuf + IoBuf + IoBufMut + SetLen,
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
    let hdr = frame_len.to_be_bytes();
    let BufResult(res, (_, (buf,))) = (&self.wr).write_vectored_all((hdr, (buf,))).await;
    match res {
      Ok(()) => (Ok(len), buf),
      Err(err) => (Err(LinkError::Io(err)), buf),
    }
  }

  async fn recv_from(&self, mut buf: B) -> (LinkResult<(usize, LinkAddr)>, B) {
    let hdr = [0u8; 2];
    let BufResult(res, hdr) = (&self.rd).read_exact(hdr).await;
    if let Err(err) = res {
      let mapped = if err.kind() == ErrorKind::UnexpectedEof {
        LinkError::Closed
      } else {
        LinkError::Io(err)
      };
      return (Err(mapped), buf);
    }
    let frame_len = usize::from(u16::from_be_bytes(hdr));
    OwnedBuf::clear(&mut buf);
    if frame_len == 0 {
      return (Ok((0, self.remote)), buf);
    }
    if buf.capacity() < frame_len && IoBufMut::reserve(&mut buf, frame_len).is_err() {
      return (
        Err(LinkError::MsgTooLarge {
          max: buf.capacity(),
          got: frame_len,
        }),
        buf,
      );
    }
    let slice = buf.slice(0..frame_len);
    let BufResult(res, slice) = (&self.rd).read_exact(slice).await;
    let buf = slice.into_inner();
    if let Err(err) = res {
      let mapped = if err.kind() == ErrorKind::UnexpectedEof {
        LinkError::Closed
      } else {
        LinkError::Io(err)
      };
      return (Err(mapped), buf);
    }
    (Ok((frame_len, self.remote)), buf)
  }
}

/// Asynchronous TCP listener producing framed [`CompioTcpLink`] connections.
pub struct CompioTcpListener {
  listener: TcpListener,
  local: LinkAddr,
}

impl CompioTcpListener {
  pub async fn bind(addr: SocketAddr) -> Result<Self> {
    let listener = TcpListener::bind(addr).await?;
    let local = LinkAddr::from_tcp_addr(listener.local_addr()?);
    Ok(Self { listener, local })
  }

  #[must_use]
  pub const fn local_addr(&self) -> &LinkAddr {
    &self.local
  }

  pub async fn accept(&self, id: LinkId) -> Result<CompioTcpLink> {
    let (stream, _) = self.listener.accept().await?;
    CompioTcpLink::from_stream(stream, id)
  }
}
