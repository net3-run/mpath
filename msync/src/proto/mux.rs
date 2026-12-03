use bytes::{Buf, Bytes, BytesMut};
use ihash::{HashMap, HashMapExt};

use crate::{
  Error, Result,
  proto::{MAX_FRAME_LEN, frame::SyncFrame},
};

const MAX_STREAM_BUF_BYTES: usize = MAX_FRAME_LEN * 2;
const MAX_MUX_TOTAL_BYTES: usize = 16 * 1024 * 1024;
/// Retain up to one 4 MiB frame worth of reassembly buffer per stream to avoid
/// repeated `mmap`/`munmap` churn on large fragmented frames.
const STREAM_BUF_RETAIN_CAP: usize = 4 * 1024 * 1024;
/// A 1.15 GiB pull peaked near 568 MiB RSS while the mux held four drained
/// streams at the full 4 MiB retain cap. Keeping four buffers bounds the
/// reassembly footprint at 16 MiB without affecting in-flight frames.
const MAX_RETAINED_STREAM_CNT: usize = 4;

/// Pending bytes of one stream waiting for its terminating frame boundary.
#[derive(Default)]
struct StreamBuf {
  buf: BytesMut,
}

impl StreamBuf {
  fn is_empty(&self) -> bool {
    self.buf.is_empty()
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

  /// Appends an owned `Bytes` chunk received on `stream_id` and returns any
  /// complete decoded frames with zero payload copies.
  pub fn push_bytes(&mut self, stream_id: u32, data: Bytes) -> Result<Vec<SyncFrame>> {
    let mut out = Vec::new();
    let has_unread = self
      .buf_map
      .get(&stream_id)
      .is_some_and(|sb| !sb.is_empty());
    if has_unread {
      self.push_buffered(stream_id, &data, &mut out)?;
    } else {
      self.push_direct_owned(stream_id, data, &mut out)?;
    }
    Ok(out)
  }

  /// Appends `data` received on `stream_id` and returns any complete decoded frames.
  pub fn push(&mut self, stream_id: u32, data: &[u8]) -> Result<Vec<SyncFrame>> {
    self.push_bytes(stream_id, Bytes::copy_from_slice(data))
  }

  /// Decodes `data` in place when the stream has no pending bytes.
  fn push_direct_owned(
    &mut self,
    stream_id: u32,
    data: Bytes,
    out: &mut Vec<SyncFrame>,
  ) -> Result<()> {
    if data.len() > MAX_STREAM_BUF_BYTES
      || self.total_buf_bytes.saturating_add(data.len()) > MAX_MUX_TOTAL_BYTES
    {
      return Err(Error::Protocol);
    }
    let cursor = decode_frames_from_bytes(&data, out)?;
    if cursor == data.len() {
      self.release_drained(stream_id);
      return Ok(());
    }
    let rem = &data[cursor..];
    let reserve_len = self.direct_reserve_len(rem);
    let sb = self.buf_map.entry(stream_id).or_default();
    sb.buf.clear();
    sb.buf.reserve(reserve_len);
    sb.buf.extend_from_slice(rem);
    self.total_buf_bytes += rem.len();
    Ok(())
  }

  /// Appends `data` to pending bytes and splits completed frames via `BytesMut::split_to`.
  fn push_buffered(&mut self, stream_id: u32, data: &[u8], out: &mut Vec<SyncFrame>) -> Result<()> {
    let map_len = self.buf_map.len();
    let sb = self.buf_map.get(&stream_id).ok_or(Error::Protocol)?;
    let cur_len = sb.buf.len();
    if cur_len.saturating_add(data.len()) > MAX_STREAM_BUF_BYTES
      || self.total_buf_bytes.saturating_add(data.len()) > MAX_MUX_TOTAL_BYTES
    {
      return Err(Error::Protocol);
    }
    let budget = MAX_MUX_TOTAL_BYTES
      .saturating_sub(self.total_buf_bytes)
      .saturating_add(cur_len)
      .min(MAX_STREAM_BUF_BYTES);
    let target = reserve_target(&sb.buf, data, budget)?;

    let sb = self.buf_map.get_mut(&stream_id).ok_or(Error::Protocol)?;
    sb.buf.reserve(target.saturating_sub(sb.buf.len()));
    sb.buf.extend_from_slice(data);
    self.total_buf_bytes += data.len();

    while sb.buf.len() >= 4 {
      let body_len = peek_body_len(&sb.buf).ok_or(Error::Protocol)?;
      if body_len > MAX_FRAME_LEN {
        return Err(Error::Protocol);
      }
      let frame_len = 4 + body_len;
      if sb.buf.len() < frame_len {
        break;
      }
      let mut frame_bytes = sb.buf.split_to(frame_len);
      frame_bytes.advance(4);
      self.total_buf_bytes -= frame_len;
      out.push(SyncFrame::decode_owned(frame_bytes.freeze())?);
    }
    let release = sb.is_empty()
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

/// Decodes every complete frame in `src` zero-copy and returns the consumed byte count.
fn decode_frames_from_bytes(src: &Bytes, out: &mut Vec<SyncFrame>) -> Result<usize> {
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
    let body = src.slice(cursor + 4..frame_end);
    out.push(SyncFrame::decode_owned(body)?);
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
