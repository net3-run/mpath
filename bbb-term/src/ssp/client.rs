use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use autozstd::decode_limit;
use bytes::{Bytes, BytesMut};
use mpath_codec::Reader;

use super::{
  FrameCodec, MAX_HOST_SNAPSHOT_CNT, MAX_PAYLOAD_BYTES, MAX_USER_EVENT_CNT, Snapshot, UserEvent,
  frag::FragAssembler, frame::decode_host_frame_ref, user::encode_user_msg,
};
use crate::{
  bufencode::{ENCODE_BUF_MIN, encode_bytes_mut_with},
  diff::{decode_apply_diff, diff_is_full_screen},
  error::Result,
  fdict::DictDecoder,
  grid::Screen,
};

/// Outcome of applying an inbound [`crate::HostFrame`] on [`SspClient`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostUpdate {
  pub frame_num: u64,
  pub echo_ack: u64,
  pub exit_code: Option<i32>,
}
/// Client-side State Synchronization Protocol receiver & input tracker.
pub struct SspClient {
  screen: Screen,
  snap_li: VecDeque<Snapshot>,
  cur_host_num: u64,
  echo_ack: u64,
  next_user_seq: u64,
  pending_li: VecDeque<(u64, UserEvent)>,
  assembler: FragAssembler,
  has_synced: bool,
  last_sent_at: Option<Instant>,
  /// Reused client-to-host datagram buffer.
  user_msg_buf: BytesMut,
  /// Reused destination for a decompressed host diff.
  decomp_buf: Vec<u8>,
  /// Session dictionary installed from an in-band announcement.
  fdict: DictDecoder,
}

impl SspClient {
  #[must_use]
  pub fn new(col_cnt: u16, row_cnt: u16) -> Self {
    let now = Instant::now();
    let initial = Screen::new(col_cnt, row_cnt);
    let mut snap_li = VecDeque::with_capacity(MAX_HOST_SNAPSHOT_CNT);
    snap_li.push_back(Snapshot {
      num: 0,
      sent_at: now,
      screen: initial.clone(),
    });
    Self {
      screen: initial,
      snap_li,
      cur_host_num: 0,
      echo_ack: 0,
      next_user_seq: 1,
      pending_li: VecDeque::new(),
      assembler: FragAssembler::default(),
      has_synced: false,
      last_sent_at: None,
      user_msg_buf: BytesMut::with_capacity(ENCODE_BUF_MIN),
      decomp_buf: Vec::with_capacity(ENCODE_BUF_MIN),
      fdict: DictDecoder::new(),
    }
  }

  #[must_use]
  pub const fn screen(&self) -> &Screen {
    &self.screen
  }

  #[must_use]
  pub const fn has_synced(&self) -> bool {
    self.has_synced
  }

  #[must_use]
  pub const fn echo_ack(&self) -> u64 {
    self.echo_ack
  }

  /// Queues local keystrokes for transmission and returns the assigned sequence id.
  pub fn queue_key(&mut self, byte_li: &[u8]) -> u64 {
    let seq = self.next_user_seq;
    self.next_user_seq = self.next_user_seq.saturating_add(1);
    self
      .pending_li
      .push_back((seq, UserEvent::Key(byte_li.to_vec())));
    if self.pending_li.len() > MAX_USER_EVENT_CNT {
      self.pending_li.pop_front();
    }
    seq
  }

  /// Queues terminal resize notification and returns the assigned sequence id.
  pub fn queue_resize(&mut self, col_cnt: u16, row_cnt: u16) -> u64 {
    let seq = self.next_user_seq;
    self.next_user_seq = self.next_user_seq.saturating_add(1);
    // A resize carries an absolute size, so a drag storm collapses to its latest value instead
    // of replaying dozens of intermediate sizes; keep a no-op placeholder so sequence numbers
    // stay contiguous with `SspHost::on_user_msg` (`base_seq + idx`).
    for (_, ev) in &mut self.pending_li {
      if matches!(ev, UserEvent::Resize { .. }) {
        *ev = UserEvent::Key(Vec::new());
      }
    }
    self
      .pending_li
      .push_back((seq, UserEvent::Resize { col_cnt, row_cnt }));
    if self.pending_li.len() > MAX_USER_EVENT_CNT {
      self.pending_li.pop_front();
    }
    seq
  }

  /// Returns whether unacknowledged local events should be retransmitted.
  #[must_use]
  pub fn needs_resend(&self, now: Instant, interval: Duration) -> bool {
    !self.pending_li.is_empty()
      && self
        .last_sent_at
        .is_none_or(|t| now.saturating_duration_since(t) >= interval)
  }

  /// Builds an encoded [`crate::UserMsg`] carrying all unacknowledged events (or empty heartbeat).
  pub fn build_user_msg(&mut self, heartbeat: bool, now: Instant) -> Option<Bytes> {
    if self.pending_li.is_empty() && !heartbeat {
      return None;
    }
    let base_seq = self.pending_li.front().map_or(0, |(s, _)| *s);
    self.last_sent_at = Some(now);
    let ack_host_num = self.cur_host_num;
    let pending = &self.pending_li;
    encode_bytes_mut_with(&mut self.user_msg_buf, 256, |w| {
      encode_user_msg(w, base_seq, ack_host_num, pending.iter().map(|(_, ev)| ev))
    })
    .ok()?;
    let len = self.user_msg_buf.len();
    let pkt = self.user_msg_buf.split_to(len).freeze();
    if self.user_msg_buf.capacity() < 256 {
      self.user_msg_buf.reserve(ENCODE_BUF_MIN);
    }
    Some(pkt)
  }

  /// Feeds one wire fragment from `MpSession::poll_datagram`; returns `Some` when a newer
  /// complete host state frame is applied. Drops optimistic diffs whose base snapshot is
  /// missing so an incremental diff is never applied onto a blank screen.
  pub fn on_wire_fragment(&mut self, pkt: &[u8]) -> Result<Option<HostUpdate>> {
    let Some(assembled) = self
      .assembler
      .push(pkt, self.has_synced, self.cur_host_num)?
    else {
      return Ok(None);
    };
    let mut r = Reader::new(&assembled);
    let frame = decode_host_frame_ref(&mut r)?;
    if self.has_synced && frame.new_num <= self.cur_host_num {
      return Ok(None);
    }

    let raw: &[u8] = match frame.codec {
      FrameCodec::Raw => frame.diff_payload,
      FrameCodec::Zstd => {
        self.decomp_buf = decode_limit(frame.diff_payload, MAX_PAYLOAD_BYTES)?;
        &self.decomp_buf
      }
      FrameCodec::ZstdDict => {
        // A dictionary frame that cannot be opened means the announcement never landed here;
        // drop it like a missing base so the host falls back instead of breaking the session.
        if !self
          .fdict
          .decode_into(frame.diff_payload, &mut self.decomp_buf)
        {
          return Ok(None);
        }
        &self.decomp_buf
      }
      FrameCodec::ZstdDictIntro => {
        let Some((dict, body)) = DictDecoder::split_announcement(frame.diff_payload) else {
          return Ok(None);
        };
        if !self.fdict.install(dict) || !self.fdict.decode_into(body, &mut self.decomp_buf) {
          return Ok(None);
        }
        &self.decomp_buf
      }
    };

    let base_opt = self
      .snap_li
      .iter()
      .rev()
      .find(|s| s.num == frame.old_num)
      .map(|s| s.screen.clone());

    let mut target = if let Some(base) = base_opt {
      base
    } else if frame.old_num == 0 && diff_is_full_screen(raw) {
      Screen::new(self.screen.cols, self.screen.rows)
    } else {
      // Missing base snapshot from an optimistic diff: drop cleanly and wait for fallback to acked_num.
      return Ok(None);
    };

    let mut dr = Reader::new(raw);
    decode_apply_diff(&mut target, &mut dr)?;

    self.screen = target.clone();
    while self.snap_li.len() > 1
      && self
        .snap_li
        .front()
        .is_some_and(|s| s.num < frame.throwaway_num)
    {
      self.snap_li.pop_front();
    }
    if self.snap_li.len() >= MAX_HOST_SNAPSHOT_CNT {
      let evict = self.snap_li.len() / 2;
      self.snap_li.remove(evict);
    }
    self.snap_li.push_back(Snapshot {
      num: frame.new_num,
      sent_at: Instant::now(),
      screen: target,
    });

    self.has_synced = true;
    self.cur_host_num = frame.new_num;
    if frame.echo_ack > self.echo_ack {
      self.echo_ack = frame.echo_ack;
      while self
        .pending_li
        .front()
        .is_some_and(|(seq, _)| *seq <= self.echo_ack)
      {
        self.pending_li.pop_front();
      }
    }
    Ok(Some(HostUpdate {
      frame_num: frame.new_num,
      echo_ack: self.echo_ack,
      exit_code: frame.exit_code,
    }))
  }
}
