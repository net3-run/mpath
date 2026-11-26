use std::future::Future;

use crate::{ControlMsg, PeerEndpoint, error::Result};

/// Bidirectional control signaling channel once bootstrapped with a peer.
pub trait ControlChannel {
  fn remote_endpoint(&self) -> &PeerEndpoint;
  fn send(&self, msg: &ControlMsg) -> impl Future<Output = Result<()>>;
  fn recv(&self) -> impl Future<Output = Result<ControlMsg>>;
  fn close(&self) -> impl Future<Output = Result<()>>;
}

/// Pluggable control-plane transport factory (direct, relay, overlay mesh).
pub trait ControlBootstrap {
  type Channel: ControlChannel;

  fn connect(&self, peer: &PeerEndpoint) -> impl Future<Output = Result<Self::Channel>>;
  fn accept(&self) -> impl Future<Output = Result<Self::Channel>>;
}
