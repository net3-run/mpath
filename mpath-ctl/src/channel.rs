use std::future::Future;

use crate::{ControlMsg, PeerEndpoint, error::Result};

/// Bidirectional control signaling channel once bootstrapped with a peer.
pub trait ControlChannel {
  fn remote_endpoint(&self) -> &PeerEndpoint;
  fn send(&self, msg: &ControlMsg) -> impl Future<Output = Result<()>>;
  fn recv(&self) -> impl Future<Output = Result<ControlMsg>>;
  fn close(&self) -> impl Future<Output = Result<()>>;
}
