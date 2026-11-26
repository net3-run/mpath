use std::collections::VecDeque;

/// Outcome of pushing into a bounded drop-oldest relay forwarding queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PushOutcome {
  Enqueued,
  EvictedOldest,
}

/// Bounded drop-oldest relay forwarding queue preventing OOM under slow receivers.
#[derive(Clone, Debug)]
pub struct RelayQueue<T> {
  item_cap: usize,
  byte_cap: usize,
  cur_byte: usize,
  queue: VecDeque<(usize, T)>,
}

impl<T> RelayQueue<T> {
  #[must_use]
  pub fn new(item_cap: usize, byte_cap: usize) -> Self {
    Self {
      item_cap: item_cap.max(1),
      byte_cap: byte_cap.max(1),
      cur_byte: 0,
      queue: VecDeque::with_capacity(item_cap.clamp(1, 256)),
    }
  }

  /// Enqueues an item of size `byte_len`, evicting oldest head items until bounds hold.
  pub fn push_drop_oldest(&mut self, byte_len: usize, item: T) -> PushOutcome {
    let mut evicted = false;
    while self.queue.len() >= self.item_cap
      || (!self.queue.is_empty() && self.cur_byte.saturating_add(byte_len) > self.byte_cap)
    {
      if let Some((old_len, _)) = self.queue.pop_front() {
        self.cur_byte = self.cur_byte.saturating_sub(old_len);
        evicted = true;
      } else {
        break;
      }
    }
    self.cur_byte = self.cur_byte.saturating_add(byte_len);
    self.queue.push_back((byte_len, item));
    if evicted {
      PushOutcome::EvictedOldest
    } else {
      PushOutcome::Enqueued
    }
  }

  pub fn pop(&mut self) -> Option<T> {
    let (len, item) = self.queue.pop_front()?;
    self.cur_byte = self.cur_byte.saturating_sub(len);
    Some(item)
  }

  #[must_use]
  pub fn len(&self) -> usize {
    self.queue.len()
  }

  #[must_use]
  pub fn is_empty(&self) -> bool {
    self.queue.is_empty()
  }

  #[must_use]
  pub const fn queued_byte(&self) -> usize {
    self.cur_byte
  }
}
