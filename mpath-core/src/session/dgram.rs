use bytes::Bytes;

use super::{MpSession, PENDING_DGRAM_CAP, READY_DGRAM_CAP};
use crate::{
  error::{Error, Result},
  wire::{DGRAM_FRAME_OVERHEAD, HEADER_LEN},
};

impl MpSession {
  /// Maximum application payload that can fit into a single unreliable datagram
  /// on the smallest live path, accounting for the packet header and the
  /// [`Frame::Datagram`] tag + length prefix.
  #[must_use]
  pub fn max_datagram_payload(&self) -> usize {
    let min_mtu = self
      .path_li
      .iter()
      .filter(|p| p.state.is_live())
      .map(|p| usize::from(p.mtu).min(usize::from(self.peer_mtu)))
      .min()
      .unwrap_or_else(|| usize::from(self.cfg.mtu_clamped(self.cfg.mtu_base)));
    min_mtu.saturating_sub(HEADER_LEN + DGRAM_FRAME_OVERHEAD)
  }

  pub fn queue_datagram(&mut self, data: Bytes) -> Result<()> {
    if self.is_closed() {
      return Err(Error::Closed(self.close_reason()));
    }
    if u16::try_from(data.len()).is_err() {
      return Err(Error::Frame);
    }
    if self.pending_dgram.len() >= PENDING_DGRAM_CAP {
      self.pending_dgram.pop_front();
    }
    self.pending_dgram.push_back(data);
    Ok(())
  }

  pub fn poll_datagram(&mut self) -> Option<Bytes> {
    self.ready_dgram.pop_front()
  }

  pub(crate) fn push_ready_dgram(&mut self, data: Bytes) {
    if self.ready_dgram.len() >= READY_DGRAM_CAP {
      self.ready_dgram.pop_front();
    }
    self.ready_dgram.push_back(data);
  }
}
