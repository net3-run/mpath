use std::collections::VecDeque;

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

/// Received segments of one block, kept sorted by offset. Segments never
/// overlap (retransmissions are exact), so coverage is one linear scan.
#[derive(Default)]
struct Block {
  seg_li: Vec<(u32, Bytes)>,
  /// Total bytes retained in `seg_li` and accounted in `Stream::buffered`.
  seg_byte: u64,
  /// Block length announced by the wire `msg_len` field.
  total: Option<u32>,
  /// A FIN-flagged fragment landed in this block (stream end).
  fin_seen: bool,
  /// Assembled pieces cached until the ordered cursor reaches the block.
  whole: Option<Vec<Bytes>>,
}

/// Hard cap on segments of one block; malicious fragmentation is dropped.
const SEG_MAX: usize = 4096;

impl Block {
  /// Walks the sorted segments once; returns `(covered_to, has_gap)`.
  fn cover(&self) -> (u32, bool) {
    let mut expect = 0;
    for (off, seg) in &self.seg_li {
      if *off > expect {
        return (expect, true);
      }
      expect = expect.max(off + seg.len() as u32);
    }
    (expect, false)
  }

  /// Inserts one segment; returns `false` when already covered or the block
  /// is over its segment cap.
  fn insert(&mut self, offset: u32, data: &Bytes) -> bool {
    if self.seg_li.len() >= SEG_MAX {
      return false;
    }
    let at = self.seg_li.partition_point(|(off, _)| *off < offset);
    // Reject ranges covered by either neighbour (exact retransmissions).
    if at > 0 {
      let (prev_off, prev) = &self.seg_li[at - 1];
      if offset >= *prev_off && offset + data.len() as u32 <= prev_off + prev.len() as u32 {
        return false;
      }
    }
    if let Some(&(next_off, ref next)) = self.seg_li.get(at)
      && offset >= next_off
      && offset + data.len() as u32 <= next_off + next.len() as u32
    {
      return false;
    }
    self.seg_byte += data.len() as u64;
    self.seg_li.insert(at, (offset, data.clone()));
    true
  }

  /// Assembles `[0, total)` when coverage is complete, as zero-copy slices.
  fn assemble(&self) -> Option<Vec<Bytes>> {
    let total = self.total?;
    let (covered, gap) = self.cover();
    if gap || covered < total {
      return None;
    }
    let mut piece_li = Vec::with_capacity(self.seg_li.len());
    let mut rest = total;
    for (_, seg) in &self.seg_li {
      if rest == 0 {
        break;
      }
      let take = seg.len().min(usize::try_from(rest).unwrap_or(0));
      piece_li.push(seg.slice(..take));
      rest -= take as u32;
    }
    Some(piece_li)
  }
}

/// Bidirectional state of one logical stream.
///
/// Sending keeps whole messages and fragments them on demand; receiving
/// reassembles blocks and delivers them in order unless the stream advertised
/// `FLAG_UNORDERED_OK`, in which case any complete block is handed up
/// immediately for HoL-free processing.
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
  ready: VecDeque<Chunk>,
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
      tx: VecDeque::new(),
      tx_queued_byte: 0,
      frag: None,
      frag_msg: None,
      msg_next: 0,
      una_msg: 0,
      delivered_una: 0,
      delivered_ooo: HashSet::new(),
      block_of: HashMap::new(),
      ready: VecDeque::new(),
      buffered: 0,
    }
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

  /// Inserts one received fragment and delivers the block once its
  /// fragments cover the announced `msg_len`.
  pub fn on_data(&mut self, msg_seq: u32, frag_offset: u32, msg_len: u32, fin: bool, data: Bytes) {
    if self.ordered {
      if seq_ahead(self.una_msg, msg_seq) {
        return;
      }
    } else if self.is_delivered(msg_seq) {
      return;
    }
    if self
      .block_of
      .get(&msg_seq)
      .is_some_and(|block| block.whole.is_some())
    {
      return;
    }

    let completed = {
      let block = self.block_of.entry(msg_seq).or_default();
      if fin {
        block.fin_seen = true;
      }
      if (msg_len > 0 || fin) && block.total.is_none_or(|prior| msg_len < prior) {
        block.total = Some(msg_len);
      }
      if block.insert(frag_offset, &data) {
        self.buffered += data.len() as u64;
      }
      let fin_block = block.fin_seen;
      block.assemble().map(|piece_li| (piece_li, fin_block))
    };

    let Some((piece_li, fin_block)) = completed else {
      return;
    };
    if !self.ordered || msg_seq == self.una_msg {
      self.deliver_piece_li(piece_li, fin_block);
      if !self.ordered {
        self.mark_delivered(msg_seq);
      }
      if let Some(removed) = self.block_of.remove(&msg_seq) {
        self.buffered = self.buffered.saturating_sub(removed.seg_byte);
      }
      if self.ordered {
        self.una_msg = msg_seq.wrapping_add(1);
        self.drain_ordered();
      }
    } else if let Some(block) = self.block_of.get_mut(&msg_seq) {
      // Cursor behind: cache the assembled pieces until it arrives.
      block.whole = Some(piece_li);
    }
  }

  /// Delivers assembled pieces, tagging the last one when the block is final.
  fn deliver_piece_li(&mut self, piece_li: Vec<Bytes>, fin: bool) {
    if piece_li.is_empty() {
      if fin {
        self.fin_recved = true;
        self.ready.push_back(Chunk {
          stream: self.id,
          data: Bytes::new(),
          fin: true,
        });
      }
      return;
    }
    let last = piece_li.len().saturating_sub(1);
    for (i, piece) in piece_li.into_iter().enumerate() {
      let fin = fin && i == last;
      if fin {
        self.fin_recved = true;
      }
      self.ready.push_back(Chunk {
        stream: self.id,
        data: piece,
        fin,
      });
    }
  }

  /// Delivers any cached-complete blocks the ordered cursor just reached without cloning pieces.
  fn drain_ordered(&mut self) {
    while self
      .block_of
      .get(&self.una_msg)
      .is_some_and(|block| block.whole.is_some())
    {
      let seq = self.una_msg;
      let Some(mut removed) = self.block_of.remove(&seq) else {
        return;
      };
      self.buffered = self.buffered.saturating_sub(removed.seg_byte);
      if let Some(piece_li) = removed.whole.take() {
        self.deliver_piece_li(piece_li, removed.fin_seen);
      }
      self.una_msg = seq.wrapping_add(1);
    }
  }

  /// Pops one delivered chunk; marks the stream FIN delivered at the end.
  pub fn poll_chunk(&mut self) -> Option<Chunk> {
    let chunk = self.ready.pop_front()?;
    if chunk.fin {
      self.fin_delivered = true;
    }
    Some(chunk)
  }
}
