use std::time::Instant;

use bytes::Bytes;
use mpath_link::{LinkAddr, LinkCaps};

use super::MpSession;
use crate::{
  class::StreamClass,
  error::{Error, Result},
  path::LinkPath,
  stream::{Chunk, Stream},
};

impl MpSession {
  /// Records a verified peer address so inbound replies on cross-port pairs
  /// are accepted rather than silently dropped.
  pub fn register_peer_addr(&mut self, addr: LinkAddr) {
    if !self.known_peer_li.contains(&addr) {
      self.known_peer_li.push(addr);
    }
  }

  /// Returns `true` when `addr` matches a configured or handshake-verified peer.
  #[must_use]
  pub fn is_known_peer(&self, addr: LinkAddr) -> bool {
    self.known_peer_li.contains(&addr) || self.path_li.iter().any(|p| p.remote == addr)
  }

  /// Registers one `(link, remote)` pair as a path; returns its path id.
  pub fn add_path(&mut self, link_idx: u16, remote: LinkAddr, now: Instant) -> Result<usize> {
    self.add_path_with_caps(link_idx, remote, LinkCaps::NONE, now)
  }

  /// Registers one `(link, remote)` pair carrying capability bits (`caps`) so
  /// reliable stream transports bypass packet-level ARQ and pacing.
  pub fn add_path_with_caps(
    &mut self,
    link_idx: u16,
    remote: LinkAddr,
    caps: LinkCaps,
    now: Instant,
  ) -> Result<usize> {
    if self.path_li.len() >= self.cfg.path_max {
      return Err(Error::NoPath);
    }
    let slot = self.path_li.len().min(254) as u8;
    let mtu = self.cfg.mtu_clamped(self.cfg.mtu_base);
    self.register_peer_addr(remote);
    self.path_li.push(LinkPath::new(
      link_idx, remote, slot, mtu, caps, &self.cfg, now,
    ));
    Ok(self.path_li.len() - 1)
  }

  #[must_use]
  pub fn path_cnt(&self) -> usize {
    self.path_li.len()
  }

  /// Path bind info `(link_idx, remote)` of one path id.
  #[must_use]
  pub fn path_bind(&self, path_id: usize) -> Option<(u16, LinkAddr)> {
    self.path_li.get(path_id).map(|p| (p.link_idx, p.remote))
  }

  /// Cumulative acked bytes delivered on `path_id`.
  #[must_use]
  pub fn path_delivered(&self, path_id: usize) -> u64 {
    self.path_li.get(path_id).map_or(0, |p| p.delivered)
  }

  /// Total accepted data payload bytes received on `path_id`.
  #[must_use]
  pub fn path_rx_byte(&self, path_id: usize) -> u64 {
    self.path_li.get(path_id).map_or(0, |p| p.rcv.rx_byte)
  }

  /// Total datagrams received on `path_id`.
  #[must_use]
  pub fn path_recv_pkt(&self, path_id: usize) -> u64 {
    self.path_li.get(path_id).map_or(0, |p| p.rcv.recv_pkt)
  }

  /// Pops the next fragment from the first stream of `class` carrying data.
  pub(crate) fn poll_stream_frag(
    &mut self,
    class: StreamClass,
    budget: usize,
  ) -> Option<(u32, u32, u32, u32, Bytes, u8)> {
    for (&id, stream) in &mut self.stream_of {
      if stream.class != class {
        continue;
      }
      let has_work = stream.frag.is_some()
        || !stream.tx.is_empty()
        || (stream.fin_requested && !stream.fin_sent);
      if !has_work {
        continue;
      }
      if let Some((msg_seq, offset, msg_len, payload, flag)) = stream.poll_frag(budget) {
        return Some((id, msg_seq, offset, msg_len, payload, flag));
      }
    }
    None
  }

  /// True when any stream of `class` holds transmit work.
  pub(crate) fn has_pending(&self, class: StreamClass) -> bool {
    self.stream_of.values().any(|s| {
      s.class == class && (s.frag.is_some() || !s.tx.is_empty() || (s.fin_requested && !s.fin_sent))
    })
  }

  /// True when the next pending stream of `class` requires in-order delivery.
  pub(crate) fn next_stream_ordered(&self, class: StreamClass) -> bool {
    self
      .stream_of
      .values()
      .find(|s| {
        s.class == class
          && (s.frag.is_some() || !s.tx.is_empty() || (s.fin_requested && !s.fin_sent))
      })
      .is_some_and(|s| s.ordered)
  }

  /// Total remaining unsent bytes across all streams of `class`.
  pub(crate) fn pending_tx_byte(&self, class: StreamClass) -> u64 {
    self
      .stream_of
      .values()
      .filter(|s| s.class == class)
      .map(Stream::pending_byte)
      .fold(0u64, u64::saturating_add)
  }

  /// Opens a stream and returns its id (client odd, server even).
  pub fn open_stream(&mut self, class: StreamClass, ordered: bool) -> u32 {
    let id = self.next_stream;
    self.next_stream = self.next_stream.wrapping_add(2);
    self.stream_of.insert(id, Stream::new(id, class, ordered));
    id
  }

  /// Current lane class of a stream.
  #[must_use]
  pub fn stream_class(&self, stream_id: u32) -> Option<StreamClass> {
    self.stream_of.get(&stream_id).map(|s| s.class)
  }

  /// Lazily creates a stream observed on the wire (receiver side). The class
  /// defaults to `Highspeed`; ordering follows the frame flags.
  pub(crate) fn ensure_stream(&mut self, stream_id: u32, ordered: bool) {
    self
      .stream_of
      .entry(stream_id)
      .or_insert_with(|| Stream::new(stream_id, StreamClass::Highspeed, ordered));
  }

  /// Hot-switches the lane class of a live stream; future packets ride the
  /// other congestion engine without renegotiation.
  pub fn set_stream_class(&mut self, stream_id: u32, class: StreamClass) -> Result<()> {
    let stream = self
      .stream_of
      .get_mut(&stream_id)
      .ok_or(Error::StreamGone(stream_id))?;
    stream.class = class;
    Ok(())
  }

  /// Queues one message (a block) for transmission; unbounded blocks are
  /// fragmented per-MTU at transmit time.
  pub fn queue_send(&mut self, stream_id: u32, data: Bytes) -> Result<usize> {
    let cap = self.cfg.max_wnd_clamped();
    let stream = self
      .stream_of
      .get_mut(&stream_id)
      .ok_or(Error::StreamGone(stream_id))?;
    if stream.tx_queued_byte + data.len() as u64 > cap {
      return Err(Error::WindowFull);
    }
    let len = data.len();
    stream.tx_queued_byte += len as u64;
    stream.tx.push_back(data);
    Ok(len)
  }

  /// Requests FIN on a stream once its queue drains.
  pub fn finish_stream(&mut self, stream_id: u32) -> Result<()> {
    let stream = self
      .stream_of
      .get_mut(&stream_id)
      .ok_or(Error::StreamGone(stream_id))?;
    stream.fin_requested = true;
    Ok(())
  }

  /// Pops one delivered application chunk.
  pub fn poll_chunk(&mut self) -> Option<Chunk> {
    self.ready.pop_front()
  }
}
