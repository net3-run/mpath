use ihash::{HashMap, HashMapExt};
use mpath_codec::{Decode, Reader};

use crate::{
  Error, Result,
  proto::{MAX_FRAME_LEN, frame::SyncFrame},
};

const MAX_STREAM_BUF_BYTES: usize = MAX_FRAME_LEN * 2;
const MAX_MUX_TOTAL_BYTES: usize = 16 * 1024 * 1024;
const STREAM_BUF_RETAIN_CAP: usize = 64 * 1024;
const COMPACT_MIN_HEAD: usize = 64 * 1024;
const MAX_RETAINED_STREAM_CNT: usize = 16;

/// Pending bytes of one stream, with the unread window starting at `head`.
#[derive(Default)]
struct StreamBuf {
  buf: Vec<u8>,
  head: usize,
}

impl StreamBuf {
  fn unread(&self) -> &[u8] {
    &self.buf[self.head..]
  }

  fn is_drained(&self) -> bool {
    self.head == self.buf.len()
  }
}

/// Per-stream length-prefixed frame reassembler across arbitrary multipath chunk splits.
#[derive(Default)]
pub struct StreamFrameMux {
  buf_map: HashMap<u32, StreamBuf>,
  total_buf_bytes: usize,
}

impl StreamFrameMux {
  /// Creates an empty demultiplexer.
  #[must_use]
  pub fn new() -> Self {
    Self {
      buf_map: HashMap::new(),
      total_buf_bytes: 0,
    }
  }

  /// Appends `data` received on `stream_id` and returns any complete decoded frames.
  pub fn push(&mut self, stream_id: u32, data: &[u8]) -> Result<Vec<SyncFrame>> {
    let mut out = Vec::new();
    let has_unread = self
      .buf_map
      .get(&stream_id)
      .is_some_and(|sb| !sb.is_drained());
    if has_unread {
      self.push_buffered(stream_id, data, &mut out)?;
    } else {
      self.push_direct(stream_id, data, &mut out)?;
    }
    Ok(out)
  }

  /// Decodes `data` in place when the stream has no pending bytes.
  fn push_direct(&mut self, stream_id: u32, data: &[u8], out: &mut Vec<SyncFrame>) -> Result<()> {
    if data.len() > MAX_STREAM_BUF_BYTES
      || self.total_buf_bytes.saturating_add(data.len()) > MAX_MUX_TOTAL_BYTES
    {
      return Err(Error::Protocol);
    }
    let cursor = decode_frames_from_slice(data, out)?;
    if cursor == data.len() {
      self.release_drained(stream_id);
      return Ok(());
    }
    let rem = &data[cursor..];
    let reserve_len = self.direct_reserve_len(rem);
    let sb = self.buf_map.entry(stream_id).or_default();
    sb.buf.clear();
    sb.head = 0;
    sb.buf.reserve(reserve_len);
    sb.buf.extend_from_slice(rem);
    self.total_buf_bytes += rem.len();
    Ok(())
  }

  /// Appends `data` to pending bytes and decodes as many frames as possible.
  fn push_buffered(&mut self, stream_id: u32, data: &[u8], out: &mut Vec<SyncFrame>) -> Result<()> {
    let map_len = self.buf_map.len();
    let sb = self.buf_map.get(&stream_id).ok_or(Error::Protocol)?;
    let cur_len = sb.unread().len();
    if cur_len.saturating_add(data.len()) > MAX_STREAM_BUF_BYTES
      || self.total_buf_bytes.saturating_add(data.len()) > MAX_MUX_TOTAL_BYTES
    {
      return Err(Error::Protocol);
    }
    let budget = MAX_MUX_TOTAL_BYTES
      .saturating_sub(self.total_buf_bytes)
      .saturating_add(cur_len)
      .min(MAX_STREAM_BUF_BYTES);
    let target = reserve_target(sb.unread(), data, budget)?;

    let sb = self.buf_map.get_mut(&stream_id).ok_or(Error::Protocol)?;
    // `target` counts unread bytes, so compare it against the tail after `head`
    // and compact dead bytes only when they would force a reallocation.
    let unread_now = sb.buf.len() - sb.head;
    let need_after_head = target.max(unread_now + data.len());
    if sb.head > 0 && sb.head + need_after_head > sb.buf.capacity() {
      sb.buf.drain(..sb.head);
      sb.head = 0;
    }
    let unread_after = sb.buf.len() - sb.head;
    sb.buf.reserve(need_after_head.saturating_sub(unread_after));
    sb.buf.extend_from_slice(data);
    self.total_buf_bytes += data.len();

    let consumed = decode_frames_from_slice(&sb.buf[sb.head..], out)?;
    sb.head += consumed;
    self.total_buf_bytes -= consumed;
    if sb.is_drained() {
      sb.buf.clear();
      sb.head = 0;
    } else if sb.head >= COMPACT_MIN_HEAD && sb.head * 2 >= sb.buf.len() {
      sb.buf.drain(..sb.head);
      sb.head = 0;
    }
    let release = sb.is_drained()
      && (sb.buf.capacity() > STREAM_BUF_RETAIN_CAP || map_len > MAX_RETAINED_STREAM_CNT);
    if release {
      self.buf_map.remove(&stream_id);
    }
    Ok(())
  }

  /// Pre-reserves the pending frame size so the next append needs no growth.
  fn direct_reserve_len(&self, rem: &[u8]) -> usize {
    let budget = MAX_MUX_TOTAL_BYTES
      .saturating_sub(self.total_buf_bytes)
      .min(MAX_STREAM_BUF_BYTES);
    let Some(body_len) = peek_body_len(rem) else {
      return rem.len();
    };
    let frame_len = body_len.saturating_add(4);
    if frame_len <= budget {
      frame_len
    } else {
      rem.len()
    }
  }

  /// Drops a drained stream buffer when it exceeds the retention cap.
  fn release_drained(&mut self, stream_id: u32) {
    let map_len = self.buf_map.len();
    let Some(sb) = self.buf_map.get_mut(&stream_id) else {
      return;
    };
    sb.buf.clear();
    sb.head = 0;
    if sb.buf.capacity() > STREAM_BUF_RETAIN_CAP || map_len > MAX_RETAINED_STREAM_CNT {
      self.buf_map.remove(&stream_id);
    }
  }
}

/// Computes the buffer size that fits the pending frame in one growth.
fn reserve_target(head: &[u8], data: &[u8], budget: usize) -> Result<usize> {
  let total_len = head.len() + data.len();
  if total_len < 4 {
    return Ok(total_len);
  }
  let body_len = peek_body_len_span(head, data).ok_or(Error::Protocol)?;
  if body_len > MAX_FRAME_LEN {
    return Err(Error::Protocol);
  }
  Ok(total_len.max(body_len.saturating_add(4)).min(budget))
}

/// Decodes every complete frame in `src` and returns the consumed byte count.
fn decode_frames_from_slice(src: &[u8], out: &mut Vec<SyncFrame>) -> Result<usize> {
  let mut cursor = 0usize;
  while src.len().saturating_sub(cursor) >= 4 {
    let body_len = peek_body_len(&src[cursor..]).ok_or(Error::Protocol)?;
    if body_len > MAX_FRAME_LEN {
      return Err(Error::Protocol);
    }
    let frame_end = cursor + 4 + body_len;
    if frame_end > src.len() {
      break;
    }
    let body = &src[cursor + 4..frame_end];
    let mut r = Reader::new(body);
    let frame = SyncFrame::decode(&mut r)?;
    if !r.is_empty() {
      return Err(Error::TrailingBytes);
    }
    out.push(frame);
    cursor = frame_end;
  }
  Ok(cursor)
}

/// Reads a big-endian body length from the first four bytes of `src`.
fn peek_body_len(src: &[u8]) -> Option<usize> {
  let raw: [u8; 4] = src.get(..4)?.try_into().ok()?;
  Some(u32::from_be_bytes(raw) as usize)
}

/// Reads a body length whose four bytes span `head` and `tail`.
fn peek_body_len_span(head: &[u8], tail: &[u8]) -> Option<usize> {
  if head.len() >= 4 {
    return peek_body_len(head);
  }
  let tail = tail.get(..4 - head.len())?;
  let mut raw = [0u8; 4];
  raw[..head.len()].copy_from_slice(head);
  raw[head.len()..].copy_from_slice(tail);
  Some(u32::from_be_bytes(raw) as usize)
}
