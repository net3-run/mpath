//! Batched write-frame draining: write-count bounds, ordering and flush semantics.

use std::{
  collections::VecDeque,
  io::{self, IoSlice},
};

use bbb::batch::{BatchSink, FlushOutcome, flush_batch};
use bytes::Bytes;

/// Records every vectored write so the tests can count syscalls and replay the byte stream.
#[derive(Default)]
struct CountingSink {
  write_cnt: usize,
  written: Vec<u8>,
  /// Bytes the sink accepts per call; `0` means "accept everything offered".
  accept_max: usize,
  /// Number of calls to serve before pretending the descriptor is full.
  call_before_block: Option<usize>,
  blocked: bool,
}

impl CountingSink {
  fn full() -> Self {
    Self::default()
  }

  fn blocked_after(accept_max: usize, call_cnt: usize) -> Self {
    Self {
      accept_max,
      call_before_block: Some(call_cnt),
      ..Self::default()
    }
  }
}

impl BatchSink for CountingSink {
  fn write_vectored(&mut self, slice_li: &mut [IoSlice<'_>]) -> io::Result<usize> {
    if self.blocked {
      return Err(io::Error::from(io::ErrorKind::WouldBlock));
    }
    self.write_cnt += 1;
    if let Some(left) = self.call_before_block.as_mut() {
      if *left == 0 {
        self.blocked = true;
        return Err(io::Error::from(io::ErrorKind::WouldBlock));
      }
      *left -= 1;
    }
    let offered = slice_li.iter().map(|s| s.len()).sum::<usize>();
    let take = if self.accept_max == 0 {
      offered
    } else {
      offered.min(self.accept_max)
    };
    let mut left = take;
    for slice in slice_li.iter() {
      if left == 0 {
        break;
      }
      let part = slice.len().min(left);
      self.written.extend_from_slice(&slice[..part]);
      left -= part;
    }
    Ok(take)
  }
}

fn queue_of(frame_li: &[&[u8]]) -> VecDeque<Bytes> {
  frame_li.iter().map(|f| Bytes::copy_from_slice(f)).collect()
}

fn concat(frame_li: &[&[u8]]) -> Vec<u8> {
  frame_li.concat()
}

#[test]
fn small_frames_share_writes_up_to_the_mtu() {
  let frame_li: Vec<Vec<u8>> = (0..10u8).map(|i| vec![b'a' + i; 100]).collect();
  let frame_ref_li: Vec<&[u8]> = frame_li.iter().map(Vec::as_slice).collect();
  let mut queue = queue_of(&frame_ref_li);
  let mut sink = CountingSink::full();

  let mut consumed = 0usize;
  let outcome = flush_batch(&mut sink, &mut queue, 400, &mut consumed);

  assert_eq!(outcome, FlushOutcome::Drained);
  assert!(queue.is_empty());
  assert_eq!(
    consumed, 1000,
    "consumed bytes must match the drained frames"
  );
  assert_eq!(sink.written, concat(&frame_ref_li));
  // 1000 B at 400 B per syscall: ceil(1000 / 400) == 3 writes, not 10.
  assert_eq!(sink.write_cnt, 1000usize.div_ceil(400));
  assert!(sink.write_cnt <= 1000usize.div_ceil(400));
}

#[test]
fn single_frame_is_exactly_one_write() {
  let mut queue = queue_of(&[b"hello"]);
  let mut sink = CountingSink::full();
  let mut consumed = 0usize;

  assert_eq!(
    flush_batch(&mut sink, &mut queue, 4096, &mut consumed),
    FlushOutcome::Drained
  );
  assert_eq!(consumed, 5);
  assert_eq!(sink.write_cnt, 1, "a lone frame must not wait or split");
  assert_eq!(sink.written, b"hello");
  // Flushing an empty queue performs no syscall (no hidden buffering across ticks).
  assert!(queue.is_empty());
  assert_eq!(
    flush_batch(&mut sink, &mut queue, 4096, &mut consumed),
    FlushOutcome::Drained
  );
  assert_eq!(
    consumed, 5,
    "an already drained queue consumes nothing more"
  );
  assert_eq!(sink.write_cnt, 1);
}

#[test]
fn frame_larger_than_the_mtu_is_split() {
  let big = vec![b'z'; 1000];
  let mut queue = queue_of(&[big.as_slice()]);
  let mut sink = CountingSink::full();
  let mut consumed = 0usize;

  assert_eq!(
    flush_batch(&mut sink, &mut queue, 300, &mut consumed),
    FlushOutcome::Drained
  );
  assert_eq!(consumed, 1000);
  assert_eq!(sink.written, big);
  assert_eq!(sink.write_cnt, 1000usize.div_ceil(300));
}

#[test]
fn uneven_frames_preserve_order_and_the_write_bound() {
  let frame_li: [&[u8]; 4] = [&[b'1'; 250], &[b'2'; 10], &[b'3'; 700], &[b'4'; 40]];
  let mut queue = queue_of(&frame_li);
  let mut sink = CountingSink::full();
  let mut consumed = 0usize;

  assert_eq!(
    flush_batch(&mut sink, &mut queue, 512, &mut consumed),
    FlushOutcome::Drained
  );
  assert_eq!(consumed, 1000);
  assert_eq!(sink.written, concat(&frame_li));
  assert!(sink.write_cnt <= 1000usize.div_ceil(512));
}

#[test]
fn would_block_keeps_the_unwritten_remainder() {
  let frame_li: [&[u8]; 3] = [b"aaaa", b"bbbb", b"cccc"];
  let mut queue = queue_of(&frame_li);
  let mut sink = CountingSink::blocked_after(6, 1);
  let mut consumed = 0usize;

  assert_eq!(
    flush_batch(&mut sink, &mut queue, 64, &mut consumed),
    FlushOutcome::WouldBlock
  );
  assert_eq!(consumed, 6, "only the written prefix counts as consumed");
  assert_eq!(sink.written, b"aaaabb");
  assert_eq!(queue.len(), 2);
  let mut rest = Vec::new();
  for frame in &queue {
    rest.extend_from_slice(frame);
  }
  assert_eq!(rest, b"bbcccc");

  // Unblocking the sink drains exactly the remainder, with no duplication or reordering.
  sink.blocked = false;
  sink.call_before_block = None;
  assert_eq!(
    flush_batch(&mut sink, &mut queue, 64, &mut consumed),
    FlushOutcome::Drained
  );
  assert_eq!(consumed, 12);
  assert!(queue.is_empty());
  assert_eq!(sink.written, concat(&frame_li));
}

#[test]
fn empty_frames_are_discarded_without_a_write() {
  let mut queue = VecDeque::new();
  queue.push_back(Bytes::new());
  queue.push_back(Bytes::from_static(b"abc"));
  queue.push_back(Bytes::new());
  let mut sink = CountingSink::full();
  let mut consumed = 0usize;

  assert_eq!(
    flush_batch(&mut sink, &mut queue, 4096, &mut consumed),
    FlushOutcome::Drained
  );
  assert_eq!(consumed, 3, "empty frames contribute no consumed bytes");
  assert_eq!(sink.write_cnt, 1);
  assert_eq!(sink.written, b"abc");
}
