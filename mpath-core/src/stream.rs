use std::{collections::VecDeque, mem};

use bytes::Bytes;
use ihash::{HashMap, HashMapExt, HashSet, HashSetExt};

use crate::{
  class::StreamClass,
  wire::{FLAG_FIN, FLAG_UNORDERED_OK, seq_ahead},
};

/// One delivered application chunk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunk {
  pub stream: u32,
  pub data: Bytes,
  /// Set on the final chunk after the peer's FIN block was delivered.
  pub fin: bool,
}

/// Received segments of one block, kept sorted by offset for direct O(1)
/// in-order append and fast contiguous completion tracking.
#[derive(Default)]
struct Block {
  seg_li: Vec<(u32, Bytes)>,
  /// Total bytes retained in `seg_li` and accounted in `Stream::buffered`.
  seg_byte: u64,
  /// Block length announced by the wire `msg_len` field.
  total: Option<u32>,
  /// Highest contiguous prefix `[0, covered_to)` covered by `seg_li`.
  covered_to: u32,
  /// A FIN-flagged fragment landed in this block (stream end).
  fin_seen: bool,
}

/// Hard cap on segments of one block (covers `WND_MAX = 64 MiB` at `MTU >= 1024`).
const SEG_MAX: usize = 65_536;

impl Block {
  /// Inserts one owned segment; returns newly buffered bytes (`0` when already covered or capped).
  fn insert(&mut self, offset: u32, data: Bytes) -> usize {
    let data_len = data.len();
    if data_len == 0 || self.is_complete() || self.seg_li.len() >= SEG_MAX {
      return 0;
    }
    let end = offset.saturating_add(data_len as u32);
    // Fast in-order path: contiguous tail append in O(1).
    if offset == self.covered_to
      && self
        .seg_li
        .last()
        .is_none_or(|(poff, p)| poff.saturating_add(p.len() as u32) <= offset)
    {
      self.seg_byte += data_len as u64;
      self.seg_li.push((offset, data));
      self.covered_to = end;
      return data_len;
    }

    let at = self.seg_li.partition_point(|(off, _)| *off < offset);
    if at > 0 {
      let (prev_off, prev) = &self.seg_li[at - 1];
      if offset >= *prev_off && end <= prev_off.saturating_add(prev.len() as u32) {
        return 0;
      }
    }
    if let Some(&(next_off, ref next)) = self.seg_li.get(at)
      && offset >= next_off
      && end <= next_off.saturating_add(next.len() as u32)
    {
      return 0;
    }
    self.seg_byte += data_len as u64;
    self.seg_li.insert(at, (offset, data));
    if offset <= self.covered_to {
      for &(off, ref seg) in &self.seg_li[at..] {
        if off > self.covered_to {
          break;
        }
        self.covered_to = self.covered_to.max(off.saturating_add(seg.len() as u32));
      }
    }
    data_len
  }

  /// O(1) completion check once `[0, total)` is contiguously covered.
  #[inline]
  fn is_complete(&self) -> bool {
    self.total.is_some_and(|total| self.covered_to >= total)
  }

  /// Moves segments directly into `out_ready` as zero-copy chunks, returning payload bytes delivered.
  fn drain_into_ready(&mut self, stream_id: u32, out_ready: &mut VecDeque<Chunk>) -> usize {
    let total = self.total.unwrap_or(0) as usize;
    if total == 0 || self.seg_li.is_empty() {
      self.seg_li.clear();
      if self.fin_seen {
        out_ready.push_back(Chunk {
          stream: stream_id,
          data: Bytes::new(),
          fin: true,
        });
      }
      return 0;
    }

    let start_idx = out_ready.len();
    let mut cursor = 0usize;
    let mut rest = total;
    let mut delivered = 0usize;
    for (off, seg) in self.seg_li.drain(..) {
      if rest == 0 {
        break;
      }
      let off_us = off as usize;
      let skip = cursor.saturating_sub(off_us);
      if skip >= seg.len() {
        continue;
      }
      let avail = seg.len() - skip;
      let take = avail.min(rest);
      let piece = if skip == 0 && take == seg.len() {
        seg
      } else {
        seg.slice(skip..skip + take)
      };
      cursor = off_us + skip + take;
      rest -= take;
      delivered += take;
      out_ready.push_back(Chunk {
        stream: stream_id,
        data: piece,
        fin: false,
      });
    }
    if self.fin_seen {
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
///
/// Sending keeps whole messages and fragments them on demand; receiving
/// reassembles blocks and delivers them directly into `MpSession`'s ready queue
/// in order unless the stream advertised `FLAG_UNORDERED_OK`.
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
  /// Tracked in `MpSession::ready_tx_stream[class as usize]`.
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
  /// Recycled segment vector capacity reused across sequential blocks without reallocating.
  spare_seg: Vec<(u32, Bytes)>,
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
      spare_seg: Vec::new(),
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
  pub fn poll_frag(&mut self, max_payload: usize) -> Option<(u32, u32, u32, Bytes, u8)> {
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
      let msg = self.tx.pop_front()?;
      self.tx_queued_byte = self.tx_queued_byte.saturating_sub(msg.len() as u64);
      self.frag_msg = Some(msg);
      let seq = self.msg_next;
      self.msg_next = self.msg_next.wrapping_add(1);
      self.frag = Some((seq, 0));
    }
    let (seq, offset) = self.frag?;
    let msg = self.frag_msg.as_ref()?;
    let off_us = usize::try_from(offset).ok()?;
    let take = msg.len().saturating_sub(off_us).min(max_payload);
    let fin = self.fin_requested && off_us + take >= msg.len() && self.tx.is_empty();
    if take == 0 && !fin {
      // Degenerate zero-length message: drop the cursor and move on.
      self.frag = None;
      self.frag_msg = None;
      return self.poll_frag(max_payload);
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
    Some((seq, offset, msg_len, payload, flag))
  }

  /// Inserts one received fragment and delivers any ready blocks directly into `out_ready`.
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
    if !fin && msg_len == 0 && !data.is_empty() {
      return 0;
    }
    if self.block_of.get(&msg_seq).is_some_and(Block::is_complete) {
      return 0;
    }

    // Fast path for complete single-fragment blocks arriving ready for immediate delivery.
    if frag_offset == 0
      && data.len() == msg_len as usize
      && (!self.ordered || msg_seq == self.una_msg)
      && !self.block_of.contains_key(&msg_seq)
    {
      if fin {
        if self.fin_msg_seq.is_none_or(|prev| seq_ahead(msg_seq, prev)) {
          self.fin_msg_seq = Some(msg_seq);
        }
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

    let complete = {
      let spare = &mut self.spare_seg;
      let block = self.block_of.entry(msg_seq).or_insert_with(|| Block {
        seg_li: mem::take(spare),
        ..Default::default()
      });
      if fin {
        block.fin_seen = true;
        if self.fin_msg_seq.is_none_or(|prev| seq_ahead(msg_seq, prev)) {
          self.fin_msg_seq = Some(msg_seq);
        }
      }
      if (msg_len > 0 || fin) && block.total.is_none_or(|prior| msg_len < prior) {
        block.total = Some(msg_len);
      }
      self.buffered += block.insert(frag_offset, data) as u64;
      block.is_complete()
    };

    if !complete {
      return 0;
    }
    if !self.ordered || msg_seq == self.una_msg {
      let Some(mut removed) = self.block_of.remove(&msg_seq) else {
        return 0;
      };
      self.buffered = self.buffered.saturating_sub(removed.seg_byte);
      if removed.fin_seen {
        self.fin_recved = true;
      }
      let mut delivered = removed.drain_into_ready(self.id, out_ready);
      if removed.seg_li.capacity() > self.spare_seg.capacity() {
        self.spare_seg = removed.seg_li;
      }
      if !self.ordered {
        self.mark_delivered(msg_seq);
      } else {
        self.una_msg = msg_seq.wrapping_add(1);
        delivered += self.drain_ordered(out_ready);
      }
      return delivered;
    }
    0
  }

  /// Drains any buffered out-of-order blocks whose `msg_seq` the ordered cursor just reached.
  fn drain_ordered(&mut self, out_ready: &mut VecDeque<Chunk>) -> usize {
    let mut delivered = 0usize;
    while self
      .block_of
      .get(&self.una_msg)
      .is_some_and(Block::is_complete)
    {
      let seq = self.una_msg;
      let Some(mut removed) = self.block_of.remove(&seq) else {
        break;
      };
      self.buffered = self.buffered.saturating_sub(removed.seg_byte);
      if removed.fin_seen {
        self.fin_recved = true;
      }
      delivered += removed.drain_into_ready(self.id, out_ready);
      if removed.seg_li.capacity() > self.spare_seg.capacity() {
        self.spare_seg = removed.seg_li;
      }
      self.una_msg = seq.wrapping_add(1);
    }
    delivered
  }
}
