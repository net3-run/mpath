use std::{
  result::Result as StdResult,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_link::{LinkAddr, LinkCaps, LinkKind};

use super::MpSession;
use crate::{
  class::StreamClass,
  config::MTU_MIN,
  error::{Error, Result},
  path::LinkPath,
  stream::{Chunk, Stream},
};

/// Decoded inbound stream fragment passed from `rx::on_data` into `MpSession::on_rx_data`.
pub(crate) struct RxFrag {
  pub stream_id: u32,
  pub ordered: bool,
  pub msg_seq: u32,
  pub frag_offset: u32,
  pub msg_len: u32,
  pub is_fin: bool,
  pub data: Bytes,
}

const MAX_RX_STREAM: usize = 4096;
const CLOSED_RX_OOO_MAX: usize = 4096;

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
    self.add_path_with_meta(link_idx, remote, caps, self.cfg.mtu_base, now)
  }

  /// Registers a path with a datagram-size hint.
  ///
  /// A non-zero `mtu_hint` caps the initial budget at `min(mtu_base, hint)` so a
  /// 1200-byte overlay (Tailscale, WireGuard, 1280-MTU tunnels) never starts by
  /// blackholing full-size packets; the PMTUD climb still probes upward. A zero
  /// hint keeps the configured base budget.
  pub fn add_path_with_meta(
    &mut self,
    link_idx: u16,
    remote: LinkAddr,
    caps: LinkCaps,
    mtu_hint: u16,
    now: Instant,
  ) -> Result<usize> {
    if self.path_li.len() >= self.cfg.path_max {
      return Err(Error::NoPath);
    }
    let slot = self.path_li.len().min(254) as u8;
    let is_ipv6 =
      caps.contains(LinkCaps::IPV6) || matches!(remote.kind, LinkKind::UdpV6 | LinkKind::TcpV6);
    let ceiling = self.cfg.mtu_ceiling(is_ipv6);
    let mtu = if caps.contains(LinkCaps::RELIABLE_STREAM) {
      if mtu_hint > 0 {
        self.cfg.mtu_clamped(mtu_hint).min(ceiling)
      } else {
        ceiling
      }
    } else {
      let family_base = if is_ipv6 { MTU_MIN } else { self.cfg.mtu_base };
      let base = self.cfg.mtu_clamped(family_base).min(ceiling);
      if mtu_hint > 0 {
        self.cfg.mtu_clamped(base.min(mtu_hint))
      } else {
        base
      }
    };
    self.register_peer_addr(remote);
    let mut path = LinkPath::new(link_idx, remote, slot, mtu, caps, &self.cfg, now);
    if !path.reliable
      && let Some(mode) = self.cc_mode
    {
      path.lane[0].switch_mode(mode, now);
      path.lane[1].switch_mode(mode, now);
    }
    path.validated = self.role == super::Role::Client;
    self.path_li.push(path);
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

  /// Current datagram-size budget (including the fixed header) of `path_id`.
  #[must_use]
  pub fn path_mtu(&self, path_id: usize) -> Option<u16> {
    self.path_li.get(path_id).map(|p| p.mtu)
  }

  /// Smoothed RTT currently measured on `path_id`.
  #[must_use]
  pub fn path_srtt(&self, path_id: usize) -> Option<Duration> {
    self.path_li.get(path_id).map(|p| p.sensor.srtt())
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

  fn take_frag_from_stream(
    &mut self,
    id: u32,
    class: StreamClass,
    cidx: usize,
    budget: usize,
  ) -> Option<(u32, u32, u32, u32, Bytes, u8)> {
    let stream = self.stream_of.get_mut(&id)?;
    if stream.class != class {
      return None;
    }
    let before_pending = stream.pending_byte();
    let before_queued = stream.tx_queued_byte;
    let out = stream.poll_frag(budget);
    let after_pending = stream.pending_byte();
    let after_queued = stream.tx_queued_byte;
    self.pending_tx_byte_by_class[cidx] = self.pending_tx_byte_by_class[cidx]
      .saturating_sub(before_pending.saturating_sub(after_pending));
    self.total_tx_queued_byte = self
      .total_tx_queued_byte
      .saturating_sub(before_queued.saturating_sub(after_queued));
    if stream.frag.is_some() {
      self.ready_tx_stream[cidx].push_front(id);
    } else if stream.has_tx_work() {
      self.ready_tx_stream[cidx].push_back(id);
    } else {
      stream.in_ready_tx = false;
    }
    out.map(|(msg_seq, offset, msg_len, payload, flag)| {
      (id, msg_seq, offset, msg_len, payload, flag)
    })
  }

  /// Pops the next fragment from the active stream queue of `class` in O(1).
  pub(crate) fn poll_stream_frag(
    &mut self,
    class: StreamClass,
    budget: usize,
  ) -> Option<(u32, u32, u32, u32, Bytes, u8)> {
    let cidx = class as usize;
    while let Some(id) = self.ready_tx_stream[cidx].pop_front() {
      if let Some(res) = self.take_frag_from_stream(id, class, cidx, budget) {
        return Some(res);
      }
    }
    None
  }

  /// Pops the first unordered fragment from `class`, bypassing HoL-blocked ordered streams.
  pub(crate) fn poll_unordered_stream_frag(
    &mut self,
    class: StreamClass,
    budget: usize,
  ) -> Option<(u32, u32, u32, u32, Bytes, u8)> {
    let cidx = class as usize;
    let pos = self.ready_tx_stream[cidx].iter().position(|id| {
      self
        .stream_of
        .get(id)
        .is_some_and(|s| s.class == class && !s.ordered)
    })?;
    let id = self.ready_tx_stream[cidx].remove(pos)?;
    self.take_frag_from_stream(id, class, cidx, budget)
  }

  /// True when `class` holds at least one queued unordered stream (O(ready_len)).
  pub(crate) fn has_unordered_pending(&self, class: StreamClass) -> bool {
    self.ready_tx_stream[class as usize].iter().any(|id| {
      self
        .stream_of
        .get(id)
        .is_some_and(|s| s.class == class && !s.ordered)
    })
  }

  /// True when any stream of `class` holds transmit work (O(1)).
  #[inline]
  pub(crate) fn has_pending(&self, class: StreamClass) -> bool {
    !self.ready_tx_stream[class as usize].is_empty()
  }

  /// True when the next pending stream of `class` requires in-order delivery (O(1)).
  pub(crate) fn next_stream_ordered(&self, class: StreamClass) -> bool {
    self.ready_tx_stream[class as usize]
      .front()
      .and_then(|id| self.stream_of.get(id))
      .is_some_and(|s| s.ordered)
  }

  /// Total remaining unsent bytes across all streams of `class` (O(1)).
  #[inline]
  pub(crate) const fn pending_tx_byte(&self, class: StreamClass) -> u64 {
    self.pending_tx_byte_by_class[class as usize]
  }

  /// Number of currently tracked active streams.
  #[must_use]
  pub fn stream_cnt(&self) -> usize {
    self.stream_of.len()
  }

  #[inline]
  const fn is_remote_stream(&self, id: u32) -> bool {
    (id & 1)
      == match self.role {
        super::Role::Server => 1,
        super::Role::Client => 0,
      }
  }

  #[inline]
  pub(crate) fn is_rx_stream_closed(&self, id: u32) -> bool {
    let (una, ooo) = if self.is_remote_stream(id) {
      (self.closed_rx_una, &self.closed_rx_ooo)
    } else {
      (self.closed_local_rx_una, &self.closed_local_rx_ooo)
    };
    super::seq_ahead(una, id) || ooo.contains(&id)
  }

  fn mark_rx_stream_closed(&mut self, id: u32) {
    let (una, ooo) = if self.is_remote_stream(id) {
      (&mut self.closed_rx_una, &mut self.closed_rx_ooo)
    } else {
      (&mut self.closed_local_rx_una, &mut self.closed_local_rx_ooo)
    };
    if id == *una {
      *una = una.wrapping_add(2);
      while ooo.remove(una) {
        *una = una.wrapping_add(2);
      }
    } else if super::seq_ahead(id, *una) && ooo.len() < CLOSED_RX_OOO_MAX {
      ooo.insert(id);
    }
  }

  /// Reclaims a completed stream from `stream_of` when all TX and/or RX state has drained.
  pub(crate) fn try_reclaim_stream(&mut self, id: u32) {
    let Some(stream) = self.stream_of.get(&id) else {
      return;
    };
    let done = match (stream.tx_seen, stream.rx_seen) {
      (true, false) => stream.is_tx_done(),
      (false, true) => stream.is_rx_done(),
      (true, true) => stream.is_tx_done() && stream.is_rx_done(),
      (false, false) => false,
    };
    if !done {
      return;
    }
    let mark_rx = stream.rx_seen;
    if let Some(removed) = self.stream_of.remove(&id)
      && removed.in_ready_tx
    {
      self.ready_tx_stream[removed.class as usize].retain(|&sid| sid != id);
    }
    if mark_rx {
      self.mark_rx_stream_closed(id);
    }
  }

  /// Opens a stream and returns its id (client odd, server even).
  pub fn open_stream(&mut self, class: StreamClass, ordered: bool) -> u32 {
    let id = self.next_stream;
    self.next_stream = self.next_stream.wrapping_add(2);
    let mut stream = Stream::new(id, class, ordered);
    stream.tx_seen = true;
    self.stream_of.insert(id, stream);
    id
  }

  /// Current lane class of a stream.
  #[must_use]
  pub fn stream_class(&self, stream_id: u32) -> Option<StreamClass> {
    self.stream_of.get(&stream_id).map(|s| s.class)
  }

  /// Feeds one received data fragment into its stream with zero intermediate copies,
  /// updating buffered accounting directly. Returns `None` if `recv_wnd` would overflow.
  pub(crate) fn on_rx_data(&mut self, frag: RxFrag, recv_wnd: u64) -> Option<usize> {
    let len = frag.data.len() as u64;
    if self.total_rx_buffered.saturating_add(len) > recv_wnd {
      return None;
    }
    if !self.stream_of.contains_key(&frag.stream_id) && self.stream_of.len() >= MAX_RX_STREAM {
      return None;
    }
    let stream = self
      .stream_of
      .entry(frag.stream_id)
      .or_insert_with(|| Stream::new(frag.stream_id, StreamClass::Highspeed, frag.ordered));
    stream.rx_seen = true;
    let before = stream.buffered;
    let delivered = stream.on_data(
      frag.msg_seq,
      frag.frag_offset,
      frag.msg_len,
      frag.is_fin,
      frag.data,
      &mut self.ready,
    );
    let after = stream.buffered;
    self.total_rx_buffered = self
      .total_rx_buffered
      .saturating_sub(before)
      .saturating_add(after);
    Some(delivered)
  }

  /// Hot-switches the lane class of a live stream; future packets ride the
  /// other congestion engine without renegotiation.
  pub fn set_stream_class(&mut self, stream_id: u32, class: StreamClass) -> Result<()> {
    let (old_class, was_in_ready, need_ready, pending_byte) = {
      let stream = self
        .stream_of
        .get_mut(&stream_id)
        .ok_or(Error::StreamGone(stream_id))?;
      let old = stream.class;
      if old == class {
        return Ok(());
      }
      let pending = stream.pending_byte();
      let was_in = stream.in_ready_tx;
      let need = stream.has_tx_work();
      stream.class = class;
      stream.in_ready_tx = need;
      (old, was_in, need, pending)
    };
    let old_idx = old_class as usize;
    let new_idx = class as usize;
    self.pending_tx_byte_by_class[old_idx] =
      self.pending_tx_byte_by_class[old_idx].saturating_sub(pending_byte);
    self.pending_tx_byte_by_class[new_idx] =
      self.pending_tx_byte_by_class[new_idx].saturating_add(pending_byte);
    if was_in_ready {
      self.ready_tx_stream[old_idx].retain(|&id| id != stream_id);
    }
    if need_ready {
      self.ready_tx_stream[new_idx].push_back(stream_id);
    }
    Ok(())
  }

  /// Queues one message (a block) for transmission; returns the input `Bytes`
  /// alongside the error on failure so zero-copy callers avoid pre-cloning.
  pub fn queue_send_or_return(
    &mut self,
    stream_id: u32,
    data: Bytes,
  ) -> StdResult<usize, (Error, Bytes)> {
    let cap = self.cfg.max_wnd_clamped();
    let Some(stream) = self.stream_of.get_mut(&stream_id) else {
      return Err((Error::StreamGone(stream_id), data));
    };
    if stream.tx_queued_byte + data.len() as u64 > cap {
      return Err((Error::WindowFull, data));
    }
    let len = data.len();
    let cidx = stream.class as usize;
    stream.tx_seen = true;
    stream.tx_queued_byte += len as u64;
    stream.tx.push_back(data);
    let need_push = !stream.in_ready_tx;
    if need_push {
      stream.in_ready_tx = true;
    }
    self.pending_tx_byte_by_class[cidx] =
      self.pending_tx_byte_by_class[cidx].saturating_add(len as u64);
    self.total_tx_queued_byte = self.total_tx_queued_byte.saturating_add(len as u64);
    if need_push {
      self.ready_tx_stream[cidx].push_back(stream_id);
    }
    Ok(len)
  }

  /// Queues one message (a block) for transmission; unbounded blocks are
  /// fragmented per-MTU at transmit time.
  pub fn queue_send(&mut self, stream_id: u32, data: Bytes) -> Result<usize> {
    self
      .queue_send_or_return(stream_id, data)
      .map_err(|(err, _)| err)
  }

  /// Requests FIN on a stream once its queue drains.
  pub fn finish_stream(&mut self, stream_id: u32) -> Result<()> {
    let (cidx, need_push) = {
      let stream = self
        .stream_of
        .get_mut(&stream_id)
        .ok_or(Error::StreamGone(stream_id))?;
      stream.tx_seen = true;
      stream.fin_requested = true;
      let push = !stream.in_ready_tx && !stream.fin_sent;
      if push {
        stream.in_ready_tx = true;
      }
      (stream.class as usize, push)
    };
    if need_push {
      self.ready_tx_stream[cidx].push_back(stream_id);
    }
    Ok(())
  }

  /// Pops one delivered application chunk and reclaims finished RX streams.
  pub fn poll_chunk(&mut self) -> Option<Chunk> {
    let chunk = self.ready.pop_front()?;
    if chunk.fin {
      if let Some(stream) = self.stream_of.get_mut(&chunk.stream) {
        stream.fin_delivered = true;
      }
      self.try_reclaim_stream(chunk.stream);
    }
    Some(chunk)
  }
}
