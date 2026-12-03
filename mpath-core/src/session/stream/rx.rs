use bytes::Bytes;

use crate::{
  class::StreamClass,
  session::{MpSession, Role, seq_ahead},
  stream::{BLOCK_META_BYTE, Chunk, Stream},
};

const MAX_RX_STREAM: usize = 4096;
const CLOSED_RX_OOO_MAX: usize = 4096;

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

impl MpSession {
  #[inline]
  const fn is_remote_stream(&self, id: u32) -> bool {
    (id & 1)
      == match self.role {
        Role::Server => 1,
        Role::Client => 0,
      }
  }

  #[inline]
  pub(crate) fn is_rx_stream_closed(&self, id: u32) -> bool {
    let (una, ooo) = if self.is_remote_stream(id) {
      (self.closed_rx_una, &self.closed_rx_ooo)
    } else {
      (self.closed_local_rx_una, &self.closed_local_rx_ooo)
    };
    seq_ahead(una, id) || ooo.contains(&id)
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
    } else if seq_ahead(id, *una) && ooo.len() < CLOSED_RX_OOO_MAX {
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
    let existed = self.stream_of.contains_key(&frag.stream_id);
    if !existed && self.stream_of.len() >= MAX_RX_STREAM {
      return None;
    }
    if !frag.is_fin && frag.msg_len == 0 {
      return Some(0);
    }
    let Ok(data_len_u32) = u32::try_from(frag.data.len()) else {
      return Some(0);
    };
    let Some(frag_end) = frag.frag_offset.checked_add(data_len_u32) else {
      return Some(0);
    };
    if frag_end > frag.msg_len {
      return Some(0);
    }
    let stream_id = frag.stream_id;
    let stream = self
      .stream_of
      .entry(stream_id)
      .or_insert_with(|| Stream::new(stream_id, StreamClass::Highspeed, frag.ordered));
    let was_rx_seen = stream.rx_seen;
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
    if delivered > 0 || charge_after.0 > 0 || charge_after.1 > 0 || stream.fin_recved {
      stream.rx_seen = true;
    } else if !existed && !was_rx_seen {
      self.stream_of.remove(&stream_id);
      return Some(0);
    }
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
