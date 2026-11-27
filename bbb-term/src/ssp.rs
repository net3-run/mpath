use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use autozstd::{Adaptive, NetSignal, Type, decode_limit};
use bytes::Bytes;
use mpath_codec::{
  Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer, decode_vec_bounded,
  encode_slice,
};

use crate::{
  diff::{FrameDiff, apply_diff, diff_screen},
  error::{Error, Result},
  grid::Screen,
  parser::VtParser,
};

const COALESCE_DELAY: Duration = Duration::from_millis(8);
const RESEND_INTERVAL: Duration = Duration::from_millis(100);
const MAX_HOST_SNAPSHOT_CNT: usize = 32;
const MAX_USER_EVENT_CNT: usize = 256;
const MAX_PAYLOAD_BYTES: usize = 4 * 1024 * 1024;
const FRAG_HDR_LEN: usize = 12;
const COMPRESS_MIN_BYTES: usize = 96;
const DEFAULT_SSP_BW_BPS: u64 = 16 * 1024 * 1024;
const DEFAULT_SSP_RTT_US: u64 = 20_000;

/// Client-to-host user input event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UserEvent {
  Key(Vec<u8>),
  Resize { col_cnt: u16, row_cnt: u16 },
}

impl Encode for UserEvent {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    match self {
      Self::Key(byte_li) => {
        w.u8(1)?;
        let len = u16::try_from(byte_li.len()).map_err(|_| CodecError::BufferFull)?;
        w.u16_be(len)?;
        w.buf(byte_li)
      }
      Self::Resize { col_cnt, row_cnt } => {
        w.u8(2)?;
        w.u16_be(*col_cnt)?;
        w.u16_be(*row_cnt)
      }
    }
  }
}

impl<'de> Decode<'de> for UserEvent {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    match r.u8()? {
      1 => {
        let len = usize::from(r.u16_be()?);
        Ok(Self::Key(r.take(len)?.to_vec()))
      }
      2 => Ok(Self::Resize {
        col_cnt: r.u16_be()?,
        row_cnt: r.u16_be()?,
      }),
      _ => Err(CodecError::Enum),
    }
  }
}

/// Client-to-host state-sync datagram carrying unacknowledged contiguous user events.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserMsg {
  pub base_seq: u64,
  pub ack_host_num: u64,
  pub event_li: Vec<UserEvent>,
}

impl Encode for UserMsg {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u64_be(self.base_seq)?;
    w.u64_be(self.ack_host_num)?;
    encode_slice(w, &self.event_li, MAX_USER_EVENT_CNT)
  }
}

impl<'de> Decode<'de> for UserMsg {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self {
      base_seq: r.u64_be()?,
      ack_host_num: r.u64_be()?,
      event_li: decode_vec_bounded(r, MAX_USER_EVENT_CNT)?,
    })
  }
}

/// Host-to-client state-sync frame (before fragmentation).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostFrame {
  pub new_num: u64,
  pub old_num: u64,
  pub echo_ack: u64,
  pub exit_code: Option<i32>,
  pub compressed: bool,
  pub diff_payload: Vec<u8>,
}

fn write_host_frame(
  w: &mut Writer<'_>,
  new_num: u64,
  old_num: u64,
  echo_ack: u64,
  exit_code: Option<i32>,
  compressed: bool,
  diff_payload: &[u8],
) -> CodecResult<()> {
  w.u64_be(new_num)?;
  w.u64_be(old_num)?;
  w.u64_be(echo_ack)?;
  match exit_code {
    Some(code) => {
      w.u8(1)?;
      w.i32_be(code)?;
    }
    None => w.u8(0)?,
  }
  w.bool(compressed)?;
  let len = u32::try_from(diff_payload.len()).map_err(|_| CodecError::BufferFull)?;
  w.u32_be(len)?;
  w.buf(diff_payload)
}

impl Encode for HostFrame {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    write_host_frame(
      w,
      self.new_num,
      self.old_num,
      self.echo_ack,
      self.exit_code,
      self.compressed,
      &self.diff_payload,
    )
  }
}

impl<'de> Decode<'de> for HostFrame {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    let new_num = r.u64_be()?;
    let old_num = r.u64_be()?;
    let echo_ack = r.u64_be()?;
    let exit_code = match r.u8()? {
      0 => None,
      1 => Some(r.i32_be()?),
      _ => return Err(CodecError::Enum),
    };
    let compressed = r.bool()?;
    let len = usize::try_from(r.u32_be()?).map_err(|_| CodecError::Truncated)?;
    if len > MAX_PAYLOAD_BYTES {
      return Err(CodecError::Truncated);
    }
    let diff_payload = r.take(len)?.to_vec();
    Ok(Self {
      new_num,
      old_num,
      echo_ack,
      exit_code,
      compressed,
      diff_payload,
    })
  }
}

/// Action decoded by [`SspHost::on_user_msg`] for the PTY driver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UserAction {
  Input(Vec<u8>),
  Resize { col_cnt: u16, row_cnt: u16 },
}

struct Snapshot {
  num: u64,
  screen: Screen,
}

/// Server-side State Synchronization Protocol state machine.
pub struct SspHost {
  parser: VtParser,
  current: Screen,
  adaptive: Adaptive,
  cur_num: u64,
  sent_li: VecDeque<Snapshot>,
  acked_num: u64,
  last_client_seq: u64,
  echo_ack: u64,
  exit_code: Option<i32>,
  dirty_since: Option<Instant>,
  last_sent_at: Option<Instant>,
  last_sent_num: u64,
  diff_buf: Vec<u8>,
  frame_buf: Vec<u8>,
}

impl SspHost {
  #[must_use]
  pub fn new(col_cnt: u16, row_cnt: u16) -> Self {
    let initial = Screen::new(col_cnt, row_cnt);
    let mut sent_li = VecDeque::with_capacity(MAX_HOST_SNAPSHOT_CNT);
    sent_li.push_back(Snapshot {
      num: 0,
      screen: initial.clone(),
    });
    Self {
      parser: VtParser::new(),
      current: initial,
      adaptive: Adaptive::new(),
      cur_num: 0,
      sent_li,
      acked_num: 0,
      last_client_seq: 0,
      echo_ack: 0,
      exit_code: None,
      dirty_since: None,
      last_sent_at: None,
      last_sent_num: 0,
      diff_buf: Vec::with_capacity(4096),
      frame_buf: Vec::with_capacity(4096),
    }
  }

  /// Feeds PTY stdout/stderr bytes into the virtual terminal, returning any DSR replies.
  pub fn push_pty_bytes(&mut self, byte_li: &[u8], now: Instant) -> Vec<u8> {
    let mut reply = Vec::new();
    if byte_li.is_empty() {
      return reply;
    }
    let prev_rev = self.current.gen_ctr;
    let prev_bell = self.current.bell_cnt;
    let prev_title = self.current.title_rev;
    let prev_cur = self.current.cursor;
    let prev_mode = self.current.mode;
    let prev_mouse = self.current.mouse_mode;
    let prev_cs = self.current.cursor_style;
    let prev_kbd = self.current.kbd_flags();
    let prev_mok = self.current.modify_other_keys;
    let prev_osc = self.current.osc_seq;
    self.parser.feed(byte_li, &mut self.current, &mut reply);
    let changed = self.current.gen_ctr != prev_rev
      || self.current.bell_cnt != prev_bell
      || self.current.title_rev != prev_title
      || self.current.cursor != prev_cur
      || self.current.mode != prev_mode
      || self.current.mouse_mode != prev_mouse
      || self.current.cursor_style != prev_cs
      || self.current.kbd_flags() != prev_kbd
      || self.current.modify_other_keys != prev_mok
      || self.current.osc_seq != prev_osc;
    if changed {
      self.cur_num = self.cur_num.saturating_add(1);
      if self.dirty_since.is_none() {
        self.dirty_since = Some(now);
      }
    }
    reply
  }

  /// Records remote process exit status to be delivered on the next frame.
  pub fn mark_exit(&mut self, code: i32, now: Instant) {
    self.exit_code = Some(code);
    self.cur_num = self.cur_num.saturating_add(1);
    if self.dirty_since.is_none() {
      self.dirty_since = Some(now);
    }
  }

  /// Processes an inbound client [`UserMsg`], deduplicating already-seen event seqs.
  pub fn on_user_msg(&mut self, msg: &UserMsg) -> Vec<UserAction> {
    if msg.ack_host_num > self.acked_num {
      self.acked_num = msg.ack_host_num;
      while self.sent_li.len() > 1 && self.sent_li.front().is_some_and(|s| s.num < self.acked_num) {
        self.sent_li.pop_front();
      }
    }
    if msg.event_li.is_empty() || msg.base_seq == 0 {
      return Vec::new();
    }

    let mut action_li = Vec::new();
    for (idx, ev) in msg.event_li.iter().enumerate() {
      let ev_seq = msg.base_seq.saturating_add(idx as u64);
      if ev_seq <= self.last_client_seq {
        continue;
      }
      self.last_client_seq = ev_seq;
      self.echo_ack = ev_seq;
      match ev {
        UserEvent::Key(byte_li) if !byte_li.is_empty() => {
          action_li.push(UserAction::Input(byte_li.clone()));
        }
        UserEvent::Resize { col_cnt, row_cnt } if *col_cnt > 0 && *row_cnt > 0 => {
          self.current.resize(*col_cnt, *row_cnt);
          self.cur_num = self.cur_num.saturating_add(1);
          action_li.push(UserAction::Resize {
            col_cnt: *col_cnt,
            row_cnt: *row_cnt,
          });
        }
        _ => {}
      }
    }
    action_li
  }

  /// Next timer deadline for coalesced frame emission.
  #[must_use]
  pub fn next_flush_at(&self) -> Option<Instant> {
    self.dirty_since.map(|since| since + COALESCE_DELAY)
  }

  /// Emits fragmented state-sync datagrams if dirty past the 8 ms coalesce gate or forced.
  pub fn poll_frame_li(
    &mut self,
    now: Instant,
    max_dgram_payload: usize,
    force_sync: bool,
  ) -> Vec<Bytes> {
    self.poll_frame_li_with_net(
      now,
      max_dgram_payload,
      force_sync,
      DEFAULT_SSP_BW_BPS,
      DEFAULT_SSP_RTT_US,
    )
  }

  /// Emits fragmented state-sync datagrams with live link throughput (`bw_bps`) and RTT (`rtt_us`).
  pub fn poll_frame_li_with_net(
    &mut self,
    now: Instant,
    max_dgram_payload: usize,
    force_sync: bool,
    bw_bps: u64,
    rtt_us: u64,
  ) -> Vec<Bytes> {
    let dirty = self.cur_num != self.last_sent_num || self.exit_code.is_some();
    let resend_due = self.acked_num < self.cur_num
      && self
        .last_sent_at
        .is_some_and(|t| now.saturating_duration_since(t) >= RESEND_INTERVAL);
    if !force_sync {
      if !dirty && !resend_due {
        return Vec::new();
      }
      if dirty
        && let Some(since) = self.dirty_since
        && now.saturating_duration_since(since) < COALESCE_DELAY
      {
        return Vec::new();
      }
    }

    let base_snap = self
      .sent_li
      .iter()
      .rev()
      .find(|s| s.num == self.acked_num)
      .or_else(|| self.sent_li.front());
    let (old_num, diff) = match base_snap {
      Some(snap) => (snap.num, diff_screen(Some(&snap.screen), &self.current)),
      None => (0, diff_screen(None, &self.current)),
    };

    encode_into_vec(&diff, &mut self.diff_buf);
    let env_opt = if self.diff_buf.len() >= COMPRESS_MIN_BYTES {
      let eff_bw = if bw_bps == 0 {
        DEFAULT_SSP_BW_BPS
      } else {
        bw_bps
      };
      let sig = NetSignal::low_latency(eff_bw, rtt_us);
      let env = self.adaptive.encode_signal(&self.diff_buf, &sig);
      if env.first() == Some(&(Type::Zstd as u8)) && env.len() < self.diff_buf.len() {
        Some(env)
      } else {
        None
      }
    } else {
      None
    };
    let (compressed, diff_payload): (bool, &[u8]) = match env_opt {
      Some(ref env) => (true, env.as_slice()),
      None => (false, self.diff_buf.as_slice()),
    };

    let new_num = self.cur_num.max(self.last_sent_num + u64::from(force_sync));
    self.cur_num = new_num;
    encode_buf_with(&mut self.frame_buf, |w| {
      write_host_frame(
        w,
        new_num,
        old_num,
        self.echo_ack,
        self.exit_code,
        compressed,
        diff_payload,
      )
    });

    if self.sent_li.back().is_none_or(|s| s.num < new_num) {
      if self.sent_li.len() >= MAX_HOST_SNAPSHOT_CNT {
        if self.sent_li.len() > 2 {
          self.sent_li.remove(self.sent_li.len() / 2);
        } else {
          self.sent_li.pop_front();
        }
      }
      self.sent_li.push_back(Snapshot {
        num: new_num,
        screen: self.current.clone(),
      });
    }

    self.dirty_since = None;
    self.last_sent_at = Some(now);
    self.last_sent_num = new_num;

    fragment_payload(new_num, &self.frame_buf, max_dgram_payload)
  }

  #[must_use]
  pub const fn current_screen(&self) -> &Screen {
    &self.current
  }
}

/// Outcome of applying an inbound [`HostFrame`] on [`SspClient`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostUpdate {
  pub frame_num: u64,
  pub echo_ack: u64,
  pub exit_code: Option<i32>,
}

/// Fragment reassembler keeping only the newest frame id.
#[derive(Default)]
struct FragAssembler {
  frame_num: u64,
  frag_cnt: u16,
  part_li: Vec<Option<Vec<u8>>>,
  got_cnt: u16,
  total_bytes: usize,
}

impl FragAssembler {
  fn push(&mut self, pkt: &[u8]) -> Result<Option<Vec<u8>>> {
    const MAX_FRAG_CNT: usize = MAX_PAYLOAD_BYTES.div_ceil(256);
    if pkt.len() < FRAG_HDR_LEN {
      return Err(Error::InvalidFrame);
    }
    let frame_num = u64::from_be_bytes(pkt[..8].try_into().map_err(|_| Error::InvalidFrame)?);
    let frag_idx = u16::from_be_bytes(pkt[8..10].try_into().map_err(|_| Error::InvalidFrame)?);
    let frag_cnt = u16::from_be_bytes(pkt[10..12].try_into().map_err(|_| Error::InvalidFrame)?);
    if frag_cnt == 0 || frag_idx >= frag_cnt || usize::from(frag_cnt) > MAX_FRAG_CNT {
      return Err(Error::InvalidFrame);
    }
    if frame_num < self.frame_num {
      return Ok(None);
    }
    if frame_num > self.frame_num {
      self.frame_num = frame_num;
      self.frag_cnt = frag_cnt;
      self.part_li = vec![None; usize::from(frag_cnt)];
      self.got_cnt = 0;
      self.total_bytes = 0;
    } else if self.frag_cnt == 0 {
      // Duplicate or retransmitted fragment for an already-completed frame.
      return Ok(None);
    } else if frag_cnt != self.frag_cnt {
      return Err(Error::InvalidFrame);
    }
    let slot = &mut self.part_li[usize::from(frag_idx)];
    if slot.is_none() {
      let chunk = &pkt[FRAG_HDR_LEN..];
      let next_total = self.total_bytes.saturating_add(chunk.len());
      if next_total > MAX_PAYLOAD_BYTES {
        return Err(Error::InvalidFrame);
      }
      self.total_bytes = next_total;
      *slot = Some(chunk.to_vec());
      self.got_cnt += 1;
    }
    if self.got_cnt < self.frag_cnt {
      return Ok(None);
    }
    let mut out = Vec::with_capacity(self.total_bytes);
    for chunk in self.part_li.drain(..).flatten() {
      out.extend_from_slice(&chunk);
    }
    self.frag_cnt = 0;
    self.got_cnt = 0;
    self.total_bytes = 0;
    Ok(Some(out))
  }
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
}

impl SspClient {
  #[must_use]
  pub fn new(col_cnt: u16, row_cnt: u16) -> Self {
    let initial = Screen::new(col_cnt, row_cnt);
    let mut snap_li = VecDeque::with_capacity(MAX_HOST_SNAPSHOT_CNT);
    snap_li.push_back(Snapshot {
      num: 0,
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

  #[must_use]
  pub const fn last_user_seq(&self) -> u64 {
    self.next_user_seq.saturating_sub(1)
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

  /// Builds an encoded [`UserMsg`] carrying all unacknowledged events (or empty heartbeat).
  pub fn build_user_msg(&mut self, heartbeat: bool, now: Instant) -> Option<Bytes> {
    if self.pending_li.is_empty() && !heartbeat {
      return None;
    }
    let base_seq = self.pending_li.front().map_or(0, |(s, _)| *s);
    let event_li: Vec<UserEvent> = self.pending_li.iter().map(|(_, ev)| ev.clone()).collect();
    self.last_sent_at = Some(now);
    let msg = UserMsg {
      base_seq,
      ack_host_num: self.cur_host_num,
      event_li,
    };
    Some(Bytes::from(encode_to_vec(&msg)))
  }

  /// Feeds one wire fragment from `MpSession::poll_datagram`; returns `Some` when a newer
  /// complete host state frame is applied.
  pub fn on_wire_fragment(&mut self, pkt: &[u8]) -> Result<Option<HostUpdate>> {
    let Some(assembled) = self.assembler.push(pkt)? else {
      return Ok(None);
    };
    let mut r = Reader::new(&assembled);
    let frame = HostFrame::decode(&mut r)?;
    if self.has_synced && frame.new_num <= self.cur_host_num {
      return Ok(None);
    }
    let raw = if frame.compressed {
      decode_limit(&frame.diff_payload, MAX_PAYLOAD_BYTES)?
    } else {
      frame.diff_payload
    };
    let mut dr = Reader::new(&raw);
    let diff = FrameDiff::decode(&mut dr)?;

    let mut target = self
      .snap_li
      .iter()
      .rev()
      .find(|s| s.num == frame.old_num)
      .map(|s| s.screen.clone())
      .unwrap_or_else(|| Screen::new(diff.cols, diff.rows));
    apply_diff(&mut target, &diff)?;

    self.screen = target.clone();
    while self.snap_li.len() > 1 && self.snap_li.front().is_some_and(|s| s.num < frame.old_num) {
      self.snap_li.pop_front();
    }
    if self.snap_li.len() >= MAX_HOST_SNAPSHOT_CNT {
      // Keep the oldest retained anchor snapshot matching `SspHost` eviction when ACKs lag.
      let evict = self.snap_li.len() / 2;
      self.snap_li.remove(evict);
    }
    self.snap_li.push_back(Snapshot {
      num: frame.new_num,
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

fn encode_buf_with<F>(buf: &mut Vec<u8>, f: F)
where
  F: Fn(&mut Writer<'_>) -> CodecResult<()>,
{
  if buf.len() < 4096 {
    buf.resize(4096, 0);
  }
  loop {
    let mut w = Writer::new(buf);
    match f(&mut w) {
      Ok(()) => {
        let len = w.position();
        buf.truncate(len);
        return;
      }
      Err(CodecError::BufferFull) => {
        buf.resize(buf.len() * 2, 0);
      }
      Err(_) => {
        buf.clear();
        return;
      }
    }
  }
}

fn encode_into_vec<T: Encode>(val: &T, buf: &mut Vec<u8>) {
  encode_buf_with(buf, |w| val.encode(w));
}

fn encode_to_vec<T: Encode>(val: &T) -> Vec<u8> {
  let mut buf = vec![0u8; 4096];
  encode_into_vec(val, &mut buf);
  buf
}

fn fragment_payload(frame_num: u64, data: &[u8], max_dgram: usize) -> Vec<Bytes> {
  let body_cap = max_dgram.saturating_sub(FRAG_HDR_LEN).max(256);
  let frag_cnt_usize = data.len().div_ceil(body_cap).max(1);
  let Ok(frag_cnt) = u16::try_from(frag_cnt_usize) else {
    return Vec::new();
  };
  let mut out = Vec::with_capacity(frag_cnt_usize);
  for (idx, chunk) in data.chunks(body_cap).enumerate() {
    let mut pkt = Vec::with_capacity(FRAG_HDR_LEN + chunk.len());
    pkt.extend_from_slice(&frame_num.to_be_bytes());
    pkt.extend_from_slice(&(idx as u16).to_be_bytes());
    pkt.extend_from_slice(&frag_cnt.to_be_bytes());
    pkt.extend_from_slice(chunk);
    out.push(Bytes::from(pkt));
  }
  out
}
