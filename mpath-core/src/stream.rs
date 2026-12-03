use std::{
  collections::{BTreeMap, VecDeque},
  mem,
};

use bytes::Bytes;
use ihash::{HashMap, HashMapExt, HashSet, HashSetExt};

use crate::{
  class::StreamClass,
  wire::{FLAG_FIN, FLAG_UNORDERED_OK, seq_ahead},
};

/// One outgoing fragment: `(msg_seq, frag_offset, msg_len, payload, flags)`.
type FragOut = (u32, u32, u32, Bytes, u8);

/// One delivered application chunk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunk {
  pub stream: u32,
  pub data: Bytes,
  /// Set on the final chunk after the peer's FIN block was delivered.
  pub fin: bool,
}

/// Hard cap on segments of one block (covers `WND_MAX = 64 MiB` at `MTU >= 1024`).
const SEG_MAX: usize = 65_536;
/// Conservative per-block bookkeeping charge (VecDeque + BTreeMap + fields) so
/// a peer cannot pin gigabytes of metadata through tiny fragments.
pub(crate) const BLOCK_META_BYTE: u64 = 128;

/// Received segments of one block: contiguous prefix accumulates in `ready_prefix` (O(1) push/pop)
/// while out-of-order islands sit in `ooo` (`BTreeMap`, O(log S)), eliminating O(S^2) shifts and
/// enabling streaming prefix delivery for the ordered head block.
#[derive(Default)]
struct Block {
  ready_prefix: VecDeque<Bytes>,
  ooo: BTreeMap<u32, Bytes>,
  /// Total bytes retained in `ready_prefix` + `ooo` and accounted in `Stream::buffered`.
  seg_byte: u64,
  /// Block length announced by the wire `msg_len` field.
  total: Option<u32>,
  /// Bytes already handed out via streaming prefix delivery `[0, delivered_to)`.
  delivered_to: u32,
  /// Highest contiguous byte offset `[0, covered_to)` covered across delivered + buffered.
  covered_to: u32,
  seg_cnt: usize,
  /// A FIN-flagged fragment landed in this block (stream end).
  fin_seen: bool,
}

impl Block {
  /// Inserts one owned segment; returns net change in buffered bytes (may be negative only on
  /// rare superset replacement, tracked via signed delta applied to `Stream::buffered` — never below 0).
  fn insert(&mut self, offset: u32, data: Bytes) {
    let data_len = data.len();
    if data_len == 0 || self.is_complete() || self.seg_cnt >= SEG_MAX {
      return;
    }
    let end = offset.saturating_add(data_len as u32);
    if end <= self.covered_to {
      return;
    }
    let (off, piece) = if offset < self.covered_to {
      let skip = (self.covered_to - offset) as usize;
      (self.covered_to, data.slice(skip..))
    } else {
      (offset, data)
    };
    if piece.is_empty() {
      return;
    }
    let piece_end = off.saturating_add(piece.len() as u32);

    if off == self.covered_to {
      let len = piece.len() as u64;
      self.ready_prefix.push_back(piece);
      self.seg_byte += len;
      self.seg_cnt += 1;
      self.covered_to = piece_end;
      self.pull_contiguous_ooo();
      return;
    }

    // Gap above `covered_to`: trim against any overlapping OOO segments cleanly.
    let mut start = off;
    let mut trimmed = piece;
    if let Some((&prev_off, prev)) = self.ooo.range(..=start).next_back() {
      let prev_end = prev_off.saturating_add(prev.len() as u32);
      if prev_end >= piece_end {
        return;
      }
      if prev_end > start {
        let skip = (prev_end - start) as usize;
        if skip >= trimmed.len() {
          return;
        }
        trimmed = trimmed.slice(skip..);
        start = prev_end;
      }
    }

    let cur_end = start.saturating_add(trimmed.len() as u32);
    while let Some((&next_off, next)) = self.ooo.range(start..).next() {
      if next_off >= cur_end {
        break;
      }
      let next_end = next_off.saturating_add(next.len() as u32);
      if next_end <= cur_end {
        if let Some(removed) = self.ooo.remove(&next_off) {
          self.seg_byte = self.seg_byte.saturating_sub(removed.len() as u64);
          self.seg_cnt = self.seg_cnt.saturating_sub(1);
        }
        continue;
      }
      // Tail overlaps `[next_off, cur_end)`: trim our tail to stop at `next_off`.
      let keep = (next_off - start) as usize;
      if keep == 0 {
        return;
      }
      trimmed = trimmed.slice(..keep);
      break;
    }

    if trimmed.is_empty() {
      return;
    }
    let add_len = trimmed.len() as u64;
    if let Some(prev) = self.ooo.insert(start, trimmed) {
      self.seg_byte = self.seg_byte.saturating_sub(prev.len() as u64);
    } else {
      self.seg_cnt += 1;
    }
    self.seg_byte += add_len;
  }

  fn pull_contiguous_ooo(&mut self) {
    while let Some(first) = self.ooo.first_entry() {
      if *first.key() > self.covered_to {
        break;
      }
      let (off, seg) = first.remove_entry();
      let seg_len = seg.len() as u64;
      let seg_end = off.saturating_add(seg.len() as u32);
      if seg_end <= self.covered_to {
        self.seg_byte = self.seg_byte.saturating_sub(seg_len);
        self.seg_cnt = self.seg_cnt.saturating_sub(1);
        continue;
      }
      if off < self.covered_to {
        let skip = (self.covered_to - off) as usize;
        let tail = seg.slice(skip..);
        let tail_len = tail.len() as u64;
        self.seg_byte = self.seg_byte.saturating_sub(seg_len) + tail_len;
        self.ready_prefix.push_back(tail);
        self.covered_to = seg_end;
      } else {
        self.ready_prefix.push_back(seg);
        self.covered_to = seg_end;
      }
    }
  }

  /// O(1) completion check once `[0, total)` is contiguously covered.
  #[inline]
  fn is_complete(&self) -> bool {
    self.total.is_some_and(|total| self.covered_to >= total)
  }

  /// Drains contiguous `ready_prefix` slices into `out_ready`. When `fin_on_empty`
  /// is true (block is complete and `fin_seen`), marks the final emitted chunk with `fin = true`.
  fn drain_prefix_into(&mut self, stream_id: u32, out_ready: &mut VecDeque<Chunk>) -> usize {
    let complete = self.is_complete();
    let total = self.total;
    let start_idx = out_ready.len();
    let mut delivered = 0usize;

    while let Some(seg) = self.ready_prefix.pop_front() {
      let seg_len = seg.len();
      self.seg_byte = self.seg_byte.saturating_sub(seg_len as u64);
      self.seg_cnt = self.seg_cnt.saturating_sub(1);

      let rest = total.map_or(usize::MAX, |t| t.saturating_sub(self.delivered_to) as usize);
      if rest == 0 {
        continue;
      }
      let take = seg_len.min(rest);
      let piece = if take == seg_len {
        seg
      } else {
        seg.slice(..take)
      };
      self.delivered_to = self.delivered_to.saturating_add(take as u32);
      delivered += take;
      if take > 0 {
        out_ready.push_back(Chunk {
          stream: stream_id,
          data: piece,
          fin: false,
        });
      }
    }

    if complete && self.fin_seen {
      if out_ready.len() > start_idx {
        if let Some(last) = out_ready.back_mut() {
          last.fin = true;
        }
      } else {
        out_ready.push_back(Chunk {
          stream: stream_id,
          data: Bytes::new(),
          fin: true,
        });
      }
    }
    delivered
  }
}

/// Bidirectional state of one logical stream.
pub struct Stream {
  pub id: u32,
  pub class: StreamClass,
  /// False when the stream advertises `FLAG_UNORDERED_OK`.
  pub ordered: bool,
  pub fin_requested: bool,
  pub fin_sent: bool,
  /// FIN block observed on the wire.
  pub fin_recved: bool,
  /// FIN block handed to the application.
  pub fin_delivered: bool,
  /// Message sequence carrying the FIN block on the receive side.
  fin_msg_seq: Option<u32>,
  /// Tracked in `MpSession` ready TX queue (`ready_tx_ordered` / `ready_tx_unordered`).
  pub(crate) in_ready_tx: bool,
  /// Stream carried outbound traffic or FIN initiated locally.
  pub(crate) tx_seen: bool,
  /// Stream received at least one inbound data frame.
  pub(crate) rx_seen: bool,
  /// Queue of whole messages waiting to be fragmented.
  pub tx: VecDeque<Bytes>,
  /// Cached total bytes queued in `tx` (O(1) stats and window checks).
  pub tx_queued_byte: u64,
  /// Fragmentation cursor `(msg_seq, byte_offset)` while splitting a message.
  pub frag: Option<(u32, u32)>,
  /// Message currently being fragmented.
  frag_msg: Option<Bytes>,
  /// Next `msg_seq` to hand out.
  pub msg_next: u32,
  /// Next in-order `msg_seq` on the receive side.
  pub una_msg: u32,
  /// Contiguous delivered `msg_seq` cursor for unordered streams.
  delivered_una: u32,
  /// Out-of-order delivered `msg_seq` values above `delivered_una`.
  delivered_ooo: HashSet<u32>,
  block_of: HashMap<u32, Block>,
  /// Recycled prefix queue capacity reused across sequential blocks without reallocating.
  spare_prefix: VecDeque<Bytes>,
  /// Received-but-undelivered bytes; the advertised window subtracts this.
  pub buffered: u64,
}

impl Stream {
  #[must_use]
  pub fn new(id: u32, class: StreamClass, ordered: bool) -> Self {
    Self {
      id,
      class,
      ordered,
      fin_requested: false,
      fin_sent: false,
      fin_recved: false,
      fin_delivered: false,
      fin_msg_seq: None,
      in_ready_tx: false,
      tx_seen: false,
      rx_seen: false,
      tx: VecDeque::new(),
      tx_queued_byte: 0,
      frag: None,
      frag_msg: None,
      msg_next: 0,
      una_msg: 0,
      delivered_una: 0,
      delivered_ooo: HashSet::new(),
      block_of: HashMap::new(),
      spare_prefix: VecDeque::new(),
      buffered: 0,
    }
  }

  /// True while outbound fragments, queued messages, or an unsent FIN remain.
  #[must_use]
  #[inline]
  pub fn has_tx_work(&self) -> bool {
    self.frag.is_some() || !self.tx.is_empty() || (self.fin_requested && !self.fin_sent)
  }

  /// True when the outbound side has finished sending all queued data and FIN.
  #[must_use]
  #[inline]
  pub fn is_tx_done(&self) -> bool {
    self.fin_sent && self.tx.is_empty() && self.frag.is_none()
  }

  /// True when the inbound side has delivered its FIN (and all earlier unordered messages).
  #[must_use]
  #[inline]
  pub fn is_rx_done(&self) -> bool {
    self.fin_delivered
      && self.block_of.is_empty()
      && self.buffered == 0
      && (self.ordered
        || self
          .fin_msg_seq
          .is_some_and(|fin_seq| seq_ahead(self.delivered_una, fin_seq)))
  }

  /// Frame flag bits shared by every data frame of the stream.
  #[must_use]
  pub const fn data_flag(&self) -> u8 {
    if self.ordered { 0 } else { FLAG_UNORDERED_OK }
  }

  /// Number of blocks currently queued in `block_of`.
  #[must_use]
  pub fn block_cnt(&self) -> usize {
    self.block_of.len()
  }

  /// Receive-window bytes charged for the block bookkeeping currently queued.
  #[must_use]
  pub fn meta_byte(&self) -> u64 {
    self.block_cnt() as u64 * BLOCK_META_BYTE
  }

  /// True when `msg_seq` already has reassembly metadata.
  #[must_use]
  pub fn has_block(&self, msg_seq: u32) -> bool {
    self.block_of.contains_key(&msg_seq)
  }

  /// True when `(msg_seq, frag_offset)` directly fills an in-order prefix gap of the
  /// ordered head block while OOO segments sit queued above it.
  #[must_use]
  #[inline]
  pub fn is_head_gap_filler(&self, msg_seq: u32, frag_offset: u32) -> bool {
    self.ordered
      && msg_seq == self.una_msg
      && self
        .block_of
        .get(&msg_seq)
        .is_some_and(|b| !b.ooo.is_empty() && frag_offset <= b.covered_to)
  }

  /// Remaining unsent bytes queued on this stream (queued messages plus active fragment tail).
  #[must_use]
  pub fn pending_byte(&self) -> u64 {
    self.tx_queued_byte.saturating_add(
      self
        .frag
        .zip(self.frag_msg.as_ref())
        .map_or(0, |((_, off), msg)| {
          (msg.len() as u64).saturating_sub(u64::from(off))
        }),
    )
  }

  /// Returns `true` when `seq` was already delivered on an unordered stream.
  fn is_delivered(&self, seq: u32) -> bool {
    seq_ahead(self.delivered_una, seq) || self.delivered_ooo.contains(&seq)
  }

  /// Marks `seq` delivered on an unordered stream and advances `delivered_una`.
  fn mark_delivered(&mut self, seq: u32) {
    if seq == self.delivered_una {
      self.delivered_una = self.delivered_una.wrapping_add(1);
      while self.delivered_ooo.remove(&self.delivered_una) {
        self.delivered_una = self.delivered_una.wrapping_add(1);
      }
    } else if seq_ahead(seq, self.delivered_una) {
      self.delivered_ooo.insert(seq);
    }
  }

  /// Pops the next fragment to transmit as
  /// `(msg_seq, frag_offset, msg_len, payload, flags)`; emits a zero-length
  /// FIN frame once the queue drained past a FIN request.
  pub fn poll_frag(&mut self, max_payload: usize) -> Option<FragOut> {
    loop {
      if self.frag.is_none() {
        if self.tx.is_empty() {
          if self.fin_requested && !self.fin_sent {
            let seq = self.msg_next;
            self.msg_next = self.msg_next.wrapping_add(1);
            self.fin_sent = true;
            return Some((seq, 0, 0, Bytes::new(), self.data_flag() | FLAG_FIN));
          }
          return None;
        }
        if max_payload == 0 {
          return None;
        }
        let msg = self.tx.pop_front()?;
        if msg.is_empty() {
          continue;
        }
        self.tx_queued_byte = self.tx_queued_byte.saturating_sub(msg.len() as u64);
        self.frag_msg = Some(msg);
        let seq = self.msg_next;
        self.msg_next = self.msg_next.wrapping_add(1);
        self.frag = Some((seq, 0));
      }
      let (seq, offset) = self.frag?;
      let msg = self.frag_msg.as_ref()?;
      let off_us = usize::try_from(offset).ok()?;
      if max_payload == 0 && off_us < msg.len() {
        return None;
      }
      let take = msg.len().saturating_sub(off_us).min(max_payload);
      let fin = self.fin_requested && off_us + take >= msg.len() && self.tx.is_empty();
      if take == 0 && !fin {
        self.frag = None;
        self.frag_msg = None;
        continue;
      }
      let payload = if take == 0 {
        Bytes::new()
      } else {
        msg.slice(off_us..off_us + take)
      };
      let msg_len = msg.len() as u32;
      let mut flag = self.data_flag();
      if fin {
        flag |= FLAG_FIN;
        self.fin_sent = true;
      }
      if fin || off_us + take >= msg.len() {
        self.frag = None;
        self.frag_msg = None;
      } else {
        self.frag = Some((seq, offset + take as u32));
      }
      return Some((seq, offset, msg_len, payload, flag));
    }
  }

  /// Inserts one received fragment and streams any ready contiguous prefix directly
  /// into `out_ready` (for the ordered head block) or on completion (otherwise).
  #[expect(
    clippy::too_many_arguments,
    reason = "flat receive hot path avoids per-packet tuple plumbing"
  )]
  pub fn on_data(
    &mut self,
    msg_seq: u32,
    frag_offset: u32,
    msg_len: u32,
    fin: bool,
    data: Bytes,
    out_ready: &mut VecDeque<Chunk>,
  ) -> usize {
    if self.ordered {
      if msg_seq != self.una_msg && !seq_ahead(msg_seq, self.una_msg) {
        return 0;
      }
    } else if self.is_delivered(msg_seq)
      || (msg_seq != self.delivered_una && !seq_ahead(msg_seq, self.delivered_una))
    {
      return 0;
    }
    if self
      .fin_msg_seq
      .is_some_and(|fin_seq| seq_ahead(msg_seq, fin_seq))
    {
      return 0;
    }
    if !fin && msg_len == 0 {
      return 0;
    }
    let Ok(data_len_u32) = u32::try_from(data.len()) else {
      return 0;
    };
    let Some(frag_end) = frag_offset.checked_add(data_len_u32) else {
      return 0;
    };
    if frag_end > msg_len {
      return 0;
    }
    if self
      .block_of
      .get(&msg_seq)
      .is_some_and(|b| b.is_complete() || b.total.is_some_and(|prior| msg_len != prior))
    {
      return 0;
    }

    // Fast path for complete single-fragment blocks arriving ready for immediate delivery.
    if frag_offset == 0
      && data.len() == msg_len as usize
      && (!self.ordered || msg_seq == self.una_msg)
      && !self.block_of.contains_key(&msg_seq)
    {
      if fin {
        self.record_fin(msg_seq);
        self.fin_recved = true;
      }
      let delivered = data.len();
      if delivered > 0 || fin {
        out_ready.push_back(Chunk {
          stream: self.id,
          data,
          fin,
        });
      }
      if !self.ordered {
        self.mark_delivered(msg_seq);
      } else {
        self.una_msg = msg_seq.wrapping_add(1);
        return delivered + self.drain_ordered(out_ready);
      }
      return delivered;
    }

    if fin {
      self.record_fin(msg_seq);
    }
    let is_head_ordered = self.ordered && msg_seq == self.una_msg;
    let stream_id = self.id;
    let (complete, mut delivered) = {
      let spare = &mut self.spare_prefix;
      let block = self.block_of.entry(msg_seq).or_insert_with(|| Block {
        ready_prefix: mem::take(spare),
        ..Default::default()
      });
      if fin {
        block.fin_seen = true;
      }
      if (msg_len > 0 || fin) && block.total.is_none() {
        block.total = Some(msg_len);
      }
      let prev_byte = block.seg_byte;
      block.insert(frag_offset, data);
      let complete = block.is_complete();
      // Defer draining until after removal when completing `msg_seq`, so
      // `fin_seen` never emits an extra empty FIN chunk from a second drain call.
      let streamed = if is_head_ordered && !complete && !block.ready_prefix.is_empty() {
        block.drain_prefix_into(stream_id, out_ready)
      } else {
        0
      };
      let after_byte = block.seg_byte;
      self.buffered = self.buffered.saturating_sub(prev_byte) + after_byte;
      (complete, streamed)
    };

    if !complete {
      return delivered;
    }
    if !self.ordered || is_head_ordered {
      let Some(removed) = self.block_of.remove(&msg_seq) else {
        return delivered;
      };
      delivered += self.finish_block(removed, out_ready);
      if !self.ordered {
        self.mark_delivered(msg_seq);
      } else {
        self.una_msg = msg_seq.wrapping_add(1);
        delivered += self.drain_ordered(out_ready);
      }
      return delivered;
    }
    delivered
  }

  fn record_fin(&mut self, msg_seq: u32) {
    if self.fin_msg_seq.is_none_or(|prev| seq_ahead(prev, msg_seq)) {
      self.fin_msg_seq = Some(msg_seq);
      self.block_of.retain(|&seq, b| {
        if seq_ahead(seq, msg_seq) {
          self.buffered = self.buffered.saturating_sub(b.seg_byte);
          false
        } else {
          true
        }
      });
    }
  }

  fn finish_block(&mut self, mut removed: Block, out_ready: &mut VecDeque<Chunk>) -> usize {
    self.buffered = self.buffered.saturating_sub(removed.seg_byte);
    if removed.fin_seen {
      self.fin_recved = true;
    }
    let delivered = removed.drain_prefix_into(self.id, out_ready);
    removed.ooo.clear();
    if removed.ready_prefix.capacity() > self.spare_prefix.capacity() {
      self.spare_prefix = removed.ready_prefix;
    }
    delivered
  }

  /// Drains any buffered complete blocks, plus any contiguous prefix of the newly exposed head block.
  fn drain_ordered(&mut self, out_ready: &mut VecDeque<Chunk>) -> usize {
    let mut delivered = 0usize;
    let stream_id = self.id;
    while !self
      .fin_msg_seq
      .is_some_and(|fin_seq| seq_ahead(self.una_msg, fin_seq))
      && self
        .block_of
        .get(&self.una_msg)
        .is_some_and(Block::is_complete)
    {
      let seq = self.una_msg;
      let Some(removed) = self.block_of.remove(&seq) else {
        break;
      };
      delivered += self.finish_block(removed, out_ready);
      self.una_msg = seq.wrapping_add(1);
    }
    if let Some(head) = self.block_of.get_mut(&self.una_msg)
      && !head.ready_prefix.is_empty()
    {
      let prev = head.seg_byte;
      delivered += head.drain_prefix_into(stream_id, out_ready);
      self.buffered = self.buffered.saturating_sub(prev) + head.seg_byte;
    }
    delivered
  }
}
