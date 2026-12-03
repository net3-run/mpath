use std::{
  rc::Rc,
  time::{Duration, Instant},
};

use bytes::Bytes;
use hio::time::timeout;
use mpath_core::{Chunk, Error, PathStat, Result, SessionStats, StreamClass};

use super::{driver::ConnView, shard::MpShardHandle};

/// Shared session facade used by both [`HioMpConn`](crate::HioMpConn) and
/// [`MuxSessionHandle`](crate::MuxSessionHandle). It forwards stream and
/// datagram I/O through the reactor shard handle and reads published driver
/// snapshots from the shared view.
pub struct MpSessionHandle {
  handle: MpShardHandle,
  view: Rc<ConnView>,
}

impl MpSessionHandle {
  pub(crate) fn from_parts(handle: MpShardHandle, view: Rc<ConnView>) -> Self {
    Self { handle, view }
  }

  /// Borrowed inner shard handle for advanced stream usage.
  #[must_use]
  pub const fn handle(&self) -> &MpShardHandle {
    &self.handle
  }

  /// Consume this handle and return the underlying shard handle.
  #[must_use]
  pub fn into_handle(self) -> MpShardHandle {
    self.handle
  }

  /// Sends one unreliable low-latency datagram.
  pub async fn send_datagram(&self, data: Bytes) -> Result<()> {
    self.handle.send_datagram(data).await
  }

  /// Non-blocking unreliable datagram send.
  pub fn try_send_datagram(&self, data: Bytes) -> Result<()> {
    self.handle.try_send_datagram(data)
  }

  /// Receives the next delivered unreliable datagram.
  pub async fn recv_datagram(&self) -> Option<Bytes> {
    self.handle.recv_datagram().await
  }

  /// Non-blocking unreliable datagram receive.
  pub fn try_recv_datagram(&self) -> Option<Bytes> {
    self.handle.try_recv_datagram()
  }

  /// Opens one ordered/unordered reliable stream.
  pub async fn open_stream(&self, class: StreamClass, ordered: bool) -> Result<u32> {
    self.handle.open_stream(class, ordered).await
  }

  /// Sends stream bytes.
  pub async fn send(&self, stream: u32, data: Bytes, fin: bool) -> Result<()> {
    self.handle.send(stream, data, fin).await
  }

  /// Receives next stream chunk.
  pub async fn recv(&self) -> Option<Chunk> {
    self.handle.recv().await
  }

  /// Gracefully closes the session.
  pub async fn close(&self) -> Result<()> {
    self.handle.close().await
  }

  /// Returns `true` once the session handshake completed and the connection is active.
  #[must_use]
  pub fn is_established(&self) -> bool {
    self.view.state() == 1
  }

  /// Waits until the handshake completes, bounded by `dur`.
  pub async fn wait_established(&self, dur: Duration) -> Result<u32> {
    timeout(dur, async {
      loop {
        let wait = self.view.state_notify.notified();
        match self.view.state() {
          1 => return Ok(self.view.conv.get()),
          2 => return Err(Error::Handshake),
          _ => wait.await,
        }
      }
    })
    .await
    .map_err(|_| Error::Handshake)?
  }

  /// Timestamp of the last authenticated inbound packet processed by the driver.
  #[must_use]
  pub fn last_recv_at(&self) -> Instant {
    self.view.last_recv_at.get()
  }

  /// Smallest smoothed RTT published across live paths.
  #[must_use]
  pub fn srtt(&self) -> Duration {
    self.view.stats.borrow().srtt
  }

  /// Latest driver-published session statistics.
  #[must_use]
  pub fn stats(&self) -> SessionStats {
    *self.view.stats.borrow()
  }

  /// Copies the driver-published per-path snapshots into `out`.
  pub fn path_stat_into(&self, out: &mut Vec<PathStat>) {
    out.clear();
    out.extend_from_slice(&self.view.path_stat.borrow());
  }
}
