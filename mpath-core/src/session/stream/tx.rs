use std::result::Result as StdResult;

use bytes::Bytes;

use crate::{
  class::StreamClass,
  error::{Error, Result},
  session::MpSession,
  stream::Stream,
};

/// One scheduled fragment: `(stream_id, msg_seq, frag_offset, msg_len, payload, flags)`.
type TxFrag = (u32, u32, u32, u32, Bytes, u8);

impl MpSession {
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
  ) -> Option<TxFrag> {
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
  pub(crate) fn poll_stream_frag(&mut self, class: StreamClass, budget: usize) -> Option<TxFrag> {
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
  ) -> Option<TxFrag> {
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
    if data.is_empty() {
      stream.tx_seen = true;
      return Ok(0);
    }
    if stream.tx_queued_byte.saturating_add(data.len() as u64) > cap {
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
}
