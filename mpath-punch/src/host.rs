use std::{
  future::{Future, poll_fn},
  pin::pin,
  task::Poll,
  time::{Duration, Instant},
};

use mpath_ctl::{ControlChannel, ControlMsg};
use mpath_link::{AsyncLink, LinkAddr, OwnedBuf};

use crate::error::Result;

/// Signaling bridge used by hole-punch strategies over a control channel or multiplexer.
pub trait PunchSignal {
  fn send_msg(&self, msg: &ControlMsg) -> impl Future<Output = Result<()>>;
  fn recv_msg(&self) -> impl Future<Output = Result<ControlMsg>>;
}

/// Zero-overhead adapter exposing any [`ControlChannel`] as a [`PunchSignal`].
pub struct CtlPunchSignal<'a, C: ControlChannel> {
  channel: &'a C,
}

impl<'a, C: ControlChannel> CtlPunchSignal<'a, C> {
  #[must_use]
  pub const fn new(channel: &'a C) -> Self {
    Self { channel }
  }
}

impl<C: ControlChannel> PunchSignal for CtlPunchSignal<'_, C> {
  async fn send_msg(&self, msg: &ControlMsg) -> Result<()> {
    Ok(self.channel.send(msg).await?)
  }

  async fn recv_msg(&self) -> Result<ControlMsg> {
    Ok(self.channel.recv().await?)
  }
}

/// Runtime-agnostic I/O & clock host executed by punch strategies on both
/// `qio` and deterministic simulation.
pub trait PunchHost {
  type Buf: OwnedBuf;
  type Link: AsyncLink<Self::Buf>;

  fn alloc_buf(&self) -> Self::Buf;

  /// Returns a temporary buffer to the host pool after probing completes.
  fn recycle_buf(&self, _buf: Self::Buf) {}

  fn bind_udp(&self, local: &LinkAddr) -> impl Future<Output = Result<Self::Link>>;
  fn bind_udp_pool(
    &self,
    local: &LinkAddr,
    cnt: usize,
  ) -> impl Future<Output = Result<Vec<Self::Link>>>;
  fn tcp_sim_open(
    &self,
    local: &LinkAddr,
    remote: &LinkAddr,
    timeout: Duration,
  ) -> impl Future<Output = Result<Self::Link>>;
  fn sleep(&self, dur: Duration) -> impl Future<Output = ()>;
  fn now(&self) -> Instant;

  /// Optional NAT-mapped address observed for a locally bound link (used by
  /// simulated or STUN-aware hosts during signaling).
  fn reflected_addr(&self, _link: &Self::Link) -> Option<LinkAddr> {
    None
  }

  /// Sets the outbound IPv4 TTL / IPv6 hop limit (`1..=255`) for a UDP link.
  fn set_ttl(&self, _link: &Self::Link, _ttl: u32) -> Result<()> {
    Ok(())
  }
}

/// Binary outcome of [`select2`].
pub enum Either<A, B> {
  Left(A),
  Right(B),
}

/// Races two single-threaded futures without `tokio` or `Send` bounds.
pub async fn select2<A: Future, B: Future>(a: A, b: B) -> Either<A::Output, B::Output> {
  let mut a = pin!(a);
  let mut b = pin!(b);
  poll_fn(|cx| {
    if let Poll::Ready(out) = a.as_mut().poll(cx) {
      return Poll::Ready(Either::Left(out));
    }
    if let Poll::Ready(out) = b.as_mut().poll(cx) {
      return Poll::Ready(Either::Right(out));
    }
    Poll::Pending
  })
  .await
}
