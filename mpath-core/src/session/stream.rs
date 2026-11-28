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
  stream::{BLOCK_META_BYTE, Chunk, Stream},
  wire::CAP_FEC,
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
  pub fn register_peer_addr(&mut self, addr: LinkAddr) {
    if let Some(idx) = self.known_peer_li.iter().position(|a| *a == addr) {
      self.known_peer_li.remove(idx);
    }
    self.known_peer_li.push(addr);
    let cap = self.cfg.path_max.saturating_mul(8).max(8);
    if self.known_peer_li.len() > cap {
      self.known_peer_li.remove(0);
    }
  }

  #[must_use]
  pub fn is_known_peer(&self, addr: LinkAddr) -> bool {
    self.known_peer_li.contains(&addr) || self.path_li.iter().any(|p| p.remote == addr)
  }

  pub fn add_path(&mut self, link_idx: u16, remote: LinkAddr, now: Instant) -> Result<usize> {
    self.add_path_with_caps(link_idx, remote, LinkCaps::NONE, now)
  }

  pub fn add_path_with_caps(
    &mut self,
    link_idx: u16,
    remote: LinkAddr,
    caps: LinkCaps,
    now: Instant,
  ) -> Result<usize> {
    self.add_path_with_meta(link_idx, remote, caps, self.cfg.mtu_base, now)
  }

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
    let now_ns = self.rel_ns(now);
    let mut path = LinkPath::new(link_idx, remote, slot, mtu, caps, &self.cfg, (now, now_ns));
    if !path.reliable {
      if let Some(mode) = self.cc_mode {
        path.lane[0].switch_mode(mode, now);
        path.lane[1].switch_mode(mode, now);
      }
      if (self.peer_cap_bits & CAP_FEC) != 0 {
        let _ = path.ensure_fec_dec();
      }
    }
    path.validated = self.role == super::Role::Client;
    self.path_li.push(path);
    Ok(self.path_li.len() - 1)
  }

  #[must_use]
  pub fn path_cnt(&self) -> usize {
    self.path_li.len()
  }

  #[must_use]
  pub fn path_bind(&self, path_id: usize) -> Option<(u16, LinkAddr)> {
    self.path_li.get(path_id).map(|p| (p.link_idx, p.remote))
  }

  #[must_use]
  pub fn path_delivered(&self, path_id: usize) -> u64 {
    self.path_li.get(path_id).map_or(0, |p| p.delivered)
  }

  #[must_use]
  pub fn path_mtu(&self, path_id: usize) -> Option<u16> {
    self.path_li.get(path_id).map(|p| p.mtu)
  }

  #[must_use]
  pub fn path_srtt(&self, path_id: usize) -> Option<Duration> {
    self.path_li.get(path_id).map(|p| p.sensor.srtt())
  }

  #[must_use]
  pub fn path_rx_byte(&self, path_id: usize) -> u64 {
    self.path_li.get(path_id).map_or(0, |p| p.rcv.rx_byte)
  }

  #[must_use]
  pub fn path_recv_pkt(&self, path_id: usize) -> u64 {
    self.path_li.get(path_id).map_or(0, |p| p.rcv.recv_pkt)
  }

  #[inline]
  fn push_ready_tx(&mut self, stream_id: u32, cidx: usize, ordered: bool) {
    if ordered {
      self.ready_tx_ordered[cidx].push_back(stream_id);
    } else {
      self.ready_tx_unordered[cidx].push_back(stream_id);
    }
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
    let ordered = stream.ordered;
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
    let q = if ordered {
      &mut self.ready_tx_ordered[cidx]
    } else {
      &mut self.ready_tx_unordered[cidx]
    };
    if stream.frag.is_some() {
      q.push_front(id);
    } else if stream.has_tx_work() {
      q.push_back(id);
    } else {
      stream.in_ready_tx = false;
    }
    out.map(|(msg_seq, offset, msg_len, payload, flag)| {
      (id, msg_seq, offset, msg_len, payload, flag)
    })
  }

  /// Pops the next fragment from `class` in O(1), alternating fairly across ordered/unordered queues.
  pub(crate) fn poll_stream_frag(
    &mut self,
    class: StreamClass,
    budget: usize,
  ) -> Option<(u32, u32, u32, u32, Bytes, u8)> {
    let cidx = class as usize;
    let prefer_unord = self.ready_tx_prefer_unordered[cidx];
    self.ready_tx_prefer_unordered[cidx] = !prefer_unord;

    let order = if prefer_unord {
      [false, true]
    } else {
      [true, false]
    };
    for pick_ordered in order {
      loop {
        let pop = if pick_ordered {
          self.ready_tx_ordered[cidx].pop_front()
        } else {
          self.ready_tx_unordered[cidx].pop_front()
        };
        let Some(id) = pop else {
          break;
        };
        if let Some(res) = self.take_frag_from_stream(id, class, cidx, budget) {
          return Some(res);
        }
        // The id was stale; keep draining this queue without recursing.
      }
    }
    None
  }

  /// Pops the next unordered fragment from `class` in strict O(1), bypassing ordered HoL streams.
  pub(crate) fn poll_unordered_stream_frag(
    &mut self,
    class: StreamClass,
    budget: usize,
  ) -> Option<(u32, u32, u32, u32, Bytes, u8)> {
    let cidx = class as usize;
    while let Some(id) = self.ready_tx_unordered[cidx].pop_front() {
      if let Some(res) = self.take_frag_from_stream(id, class, cidx, budget) {
        return Some(res);
      }
    }
    None
  }

  /// True when `class` holds at least one queued unordered stream (O(1)).
  #[inline]
  pub(crate) fn has_unordered_pending(&self, class: StreamClass) -> bool {
    !self.ready_tx_unordered[class as usize].is_empty()
  }

  /// True when any stream of `class` holds transmit work (O(1)).
  #[inline]
  pub(crate) fn has_pending(&self, class: StreamClass) -> bool {
    let cidx = class as usize;
    !self.ready_tx_ordered[cidx].is_empty() || !self.ready_tx_unordered[cidx].is_empty()
  }

  /// True when the next scheduled stream of `class` requires in-order delivery (O(1)).
  #[inline]
  pub(crate) fn next_stream_ordered(&self, class: StreamClass) -> bool {
    let cidx = class as usize;
    let ord_nonempty = !self.ready_tx_ordered[cidx].is_empty();
    let unord_nonempty = !self.ready_tx_unordered[cidx].is_empty();
    if self.ready_tx_prefer_unordered[cidx] && unord_nonempty {
      false
    } else {
      ord_nonempty
    }
  }

  #[inline]
  pub(crate) const fn pending_tx_byte(&self, class: StreamClass) -> u64 {
    self.pending_tx_byte_by_class[class as usize]
  }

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
    let Some(removed) = self.stream_of.remove(&id) else {
      return;
    };
    if removed.in_ready_tx {
      let q = if removed.ordered {
        &mut self.ready_tx_ordered[removed.class as usize]
      } else {
        &mut self.ready_tx_unordered[removed.class as usize]
      };
      q.retain(|&sid| sid != id);
    }
    let charge = (removed.buffered, removed.meta_byte());
    if mark_rx {
      self.mark_rx_stream_closed(id);
    }
    // Release the stream's window charge; reclaim normally finds it already
    // empty, but a torn-down stream must never pin the receive window.
    self.rebill_rx(charge, (0, 0));
  }

  pub fn open_stream(&mut self, class: StreamClass, ordered: bool) -> u32 {
    let id = self.next_stream;
    self.next_stream = self.next_stream.wrapping_add(2);
    let mut stream = Stream::new(id, class, ordered);
    stream.tx_seen = true;
    self.stream_of.insert(id, stream);
    id
  }

  #[must_use]
  pub fn stream_class(&self, stream_id: u32) -> Option<StreamClass> {
    self.stream_of.get(&stream_id).map(|s| s.class)
  }

  /// Feeds one received data fragment into its stream with zero intermediate copies.
  pub(crate) fn on_rx_data(&mut self, frag: RxFrag, recv_wnd: u64) -> Option<usize> {
    let len = frag.data.len() as u64;
    let new_block = self
      .stream_of
      .get(&frag.stream_id)
      .is_none_or(|s| !s.has_block(frag.msg_seq));
    let meta = if new_block { BLOCK_META_BYTE } else { 0 };
    if self
      .total_rx_buffered
      .saturating_add(self.total_rx_meta)
      .saturating_add(len)
      .saturating_add(meta)
      > recv_wnd
    {
      let head_filler = frag.ordered
        && self
          .stream_of
          .get(&frag.stream_id)
          .is_some_and(|s| s.is_head_gap_filler(frag.msg_seq, frag.frag_offset));
      if !head_filler {
        return None;
      }
    }
    if !self.stream_of.contains_key(&frag.stream_id) && self.stream_of.len() >= MAX_RX_STREAM {
      return None;
    }
    let stream = self
      .stream_of
      .entry(frag.stream_id)
      .or_insert_with(|| Stream::new(frag.stream_id, StreamClass::Highspeed, frag.ordered));
    stream.rx_seen = true;
    let charge_before = (stream.buffered, stream.meta_byte());
    let delivered = stream.on_data(
      frag.msg_seq,
      frag.frag_offset,
      frag.msg_len,
      frag.is_fin,
      frag.data,
      &mut self.ready,
    );
    let charge_after = (stream.buffered, stream.meta_byte());
    self.rebill_rx(charge_before, charge_after);
    Some(delivered)
  }

  /// Applies a stream's `(buffered, meta)` charge change to the session totals
  /// that gate the receive window.
  fn rebill_rx(&mut self, before: (u64, u64), after: (u64, u64)) {
    self.total_rx_buffered = self
      .total_rx_buffered
      .saturating_sub(before.0)
      .saturating_add(after.0);
    if after.1 >= before.1 {
      self.total_rx_meta = self.total_rx_meta.saturating_add(after.1 - before.1);
    } else {
      self.total_rx_meta = self.total_rx_meta.saturating_sub(before.1 - after.1);
    }
  }

  pub fn set_stream_class(&mut self, stream_id: u32, class: StreamClass) -> Result<()> {
    let (old_class, ordered, was_in_ready, need_ready, pending_byte) = {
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
      (old, stream.ordered, was_in, need, pending)
    };
    let old_idx = old_class as usize;
    let new_idx = class as usize;
    self.pending_tx_byte_by_class[old_idx] =
      self.pending_tx_byte_by_class[old_idx].saturating_sub(pending_byte);
    self.pending_tx_byte_by_class[new_idx] =
      self.pending_tx_byte_by_class[new_idx].saturating_add(pending_byte);
    if was_in_ready {
      let old_q = if ordered {
        &mut self.ready_tx_ordered[old_idx]
      } else {
        &mut self.ready_tx_unordered[old_idx]
      };
      old_q.retain(|&id| id != stream_id);
    }
    if need_ready {
      self.push_ready_tx(stream_id, new_idx, ordered);
    }
    Ok(())
  }

  pub fn queue_send_or_return(
    &mut self,
    stream_id: u32,
    data: Bytes,
  ) -> StdResult<usize, (Error, Bytes)> {
    let cap = self.cfg.tx_buf_max_clamped();
    let Some(stream) = self.stream_of.get_mut(&stream_id) else {
      return Err((Error::StreamGone(stream_id), data));
    };
    if stream.tx_queued_byte + data.len() as u64 > cap {
      return Err((Error::WindowFull, data));
    }
    let len = data.len();
    let cidx = stream.class as usize;
    let ordered = stream.ordered;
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
      self.push_ready_tx(stream_id, cidx, ordered);
    }
    Ok(len)
  }

  pub fn queue_send(&mut self, stream_id: u32, data: Bytes) -> Result<usize> {
    self
      .queue_send_or_return(stream_id, data)
      .map_err(|(err, _)| err)
  }

  pub fn finish_stream(&mut self, stream_id: u32) -> Result<()> {
    let (cidx, ordered, need_push) = {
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
      (stream.class as usize, stream.ordered, push)
    };
    if need_push {
      self.push_ready_tx(stream_id, cidx, ordered);
    }
    Ok(())
  }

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
