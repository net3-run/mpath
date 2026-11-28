use std::{
  borrow::Cow,
  collections::VecDeque,
  mem,
  time::{Duration, Instant},
};

use autozstd::{Level, Type, decode_limit};
use bytes::Bytes;
use mpath_codec::{
  Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer, decode_vec_bounded,
  encode_slice, encode_to_vec as codec_encode_to_vec,
};

use crate::{
  bufencode::{ENCODE_BUF_MIN, encode_buf_with},
  diff::{decode_apply_diff, diff_is_full_screen, encode_diff_to_vec},
  error::{Error, Result},
  grid::{Screen, term_mode},
  parser::VtParser,
};

const COALESCE_DELAY: Duration = Duration::from_millis(8);
const SEND_INTERVAL_MIN: Duration = Duration::from_millis(20);
const SEND_INTERVAL_MAX: Duration = Duration::from_millis(250);
const ACK_TIMEOUT_MIN: Duration = Duration::from_millis(40);
const ACK_TIMEOUT_MAX: Duration = Duration::from_millis(1000);
const MAX_HOST_SNAPSHOT_CNT: usize = 32;
const MAX_USER_EVENT_CNT: usize = 256;
const MAX_PAYLOAD_BYTES: usize = 4 * 1024 * 1024;
const FRAG_HDR_LEN: usize = 12;

/// Smallest body a sender packs into one fragment (see `fragment_payload`), used to size the
/// fragment cap so a legitimate maximum-size frame is never rejected.
const MIN_FRAG_BODY: usize = 256;
/// Upper bound for fragments in one frame. The header is attacker-controlled, so this caps the
/// reassembly buffer a single forged datagram can allocate while still admitting the largest
/// frame the encoder can produce at the smallest fragment body.
const MAX_FRAG_CNT: u16 = (MAX_PAYLOAD_BYTES / MIN_FRAG_BODY) as u16;
/// Frames are reassembled in parallel slots so an early fragment of frame `N+1` arriving on a
/// faster path cannot destroy the partial fragments of frame `N`.
const FRAG_SLOT_CNT: usize = 4;
/// Synchronized-output mode (`DEC 2026`) may hold a frame back for at most this long: enough to
/// make a TUI redraw atomic, short enough that a missing `?2026l` cannot freeze the session.
const SYNC_OUTPUT_HOLD_MAX: Duration = Duration::from_millis(120);
const COMPRESS_MIN_BYTES: usize = 96;
/// Extra bytes a diff from the acked base may cost before the cheaper optimistic base wins.
const PROSPECTIVE_SLACK: usize = 256;
const DEFAULT_SSP_BW_BPS: u64 = 16 * 1024 * 1024;
const DEFAULT_SSP_RTT_US: u64 = 20_000;

#[inline]
fn send_interval(rtt_us: u64) -> Duration {
  Duration::from_micros(rtt_us / 2).clamp(SEND_INTERVAL_MIN, SEND_INTERVAL_MAX)
}

#[inline]
fn ack_timeout(rtt_us: u64) -> Duration {
  Duration::from_micros(rtt_us.saturating_mul(2)).clamp(ACK_TIMEOUT_MIN, ACK_TIMEOUT_MAX)
}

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
  pub throwaway_num: u64,
  pub echo_ack: u64,
  pub exit_code: Option<i32>,
  pub compressed: bool,
  pub diff_payload: Vec<u8>,
}

struct HostFrameRef<'a> {
  new_num: u64,
  old_num: u64,
  throwaway_num: u64,
  echo_ack: u64,
  exit_code: Option<i32>,
  compressed: bool,
  diff_payload: &'a [u8],
}

fn write_host_frame(w: &mut Writer<'_>, frame: &HostFrameRef<'_>) -> CodecResult<()> {
  w.u64_be(frame.new_num)?;
  w.u64_be(frame.old_num)?;
  w.u64_be(frame.throwaway_num)?;
  w.u64_be(frame.echo_ack)?;
  match frame.exit_code {
    Some(code) => {
      w.u8(1)?;
      w.i32_be(code)?;
    }
    None => w.u8(0)?,
  }
  w.bool(frame.compressed)?;
  let len = u32::try_from(frame.diff_payload.len()).map_err(|_| CodecError::BufferFull)?;
  w.u32_be(len)?;
  w.buf(frame.diff_payload)
}

fn decode_host_frame_ref<'de>(r: &mut Reader<'de>) -> CodecResult<HostFrameRef<'de>> {
  let new_num = r.u64_be()?;
  let old_num = r.u64_be()?;
  let throwaway_num = r.u64_be()?;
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
  let diff_payload = r.take(len)?;
  Ok(HostFrameRef {
    new_num,
    old_num,
    throwaway_num,
    echo_ack,
    exit_code,
    compressed,
    diff_payload,
  })
}

impl Encode for HostFrame {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    let frame_ref = HostFrameRef {
      new_num: self.new_num,
      old_num: self.old_num,
      throwaway_num: self.throwaway_num,
      echo_ack: self.echo_ack,
      exit_code: self.exit_code,
      compressed: self.compressed,
      diff_payload: &self.diff_payload,
    };
    write_host_frame(w, &frame_ref)
  }
}

impl<'de> Decode<'de> for HostFrame {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    let raw = decode_host_frame_ref(r)?;
    Ok(Self {
      new_num: raw.new_num,
      old_num: raw.old_num,
      throwaway_num: raw.throwaway_num,
      echo_ack: raw.echo_ack,
      exit_code: raw.exit_code,
      compressed: raw.compressed,
      diff_payload: raw.diff_payload.to_vec(),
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
  sent_at: Instant,
  screen: Screen,
}

/// Server-side State Synchronization Protocol state machine with Mosh-style
/// optimistic `assumed_receiver_state` pipelining and SRTT-adaptive cadence.
pub struct SspHost {
  parser: VtParser,
  current: Screen,
  cur_num: u64,
  sent_li: VecDeque<Snapshot>,
  acked_num: u64,
  last_client_seq: u64,
  echo_ack: u64,
  exit_code: Option<i32>,
  dirty_since: Option<Instant>,
  /// Start of the current synchronized-output hold window, `None` while not holding.
  sync_hold_since: Option<Instant>,
  /// One hold window already timed out during this synchronized-output episode.
  sync_hold_expired: bool,
  last_sent_at: Option<Instant>,
  last_sent_num: u64,
  last_rtt_us: u64,
  diff_buf: Vec<u8>,
  /// Scratch buffer for the prospective (acked-base) diff.
  ack_diff_buf: Vec<u8>,
  frame_buf: Vec<u8>,
}

impl SspHost {
  #[must_use]
  pub fn new(col_cnt: u16, row_cnt: u16) -> Self {
    let now = Instant::now();
    let initial = Screen::new(col_cnt, row_cnt);
    let mut sent_li = VecDeque::with_capacity(MAX_HOST_SNAPSHOT_CNT);
    sent_li.push_back(Snapshot {
      num: 0,
      sent_at: now,
      screen: initial.clone(),
    });
    Self {
      parser: VtParser::new(),
      current: initial,
      cur_num: 0,
      sent_li,
      acked_num: 0,
      last_client_seq: 0,
      echo_ack: 0,
      exit_code: None,
      dirty_since: None,
      sync_hold_since: None,
      sync_hold_expired: false,
      last_sent_at: None,
      last_sent_num: 0,
      last_rtt_us: DEFAULT_SSP_RTT_US,
      diff_buf: Vec::with_capacity(ENCODE_BUF_MIN),
      ack_diff_buf: Vec::with_capacity(ENCODE_BUF_MIN),
      frame_buf: Vec::with_capacity(ENCODE_BUF_MIN),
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
  pub fn on_user_msg(&mut self, msg: &UserMsg, now: Instant) -> Vec<UserAction> {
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
          // Without this the resize stays unpublished until the application happens to write,
          // which leaves the client rendering at the old size.
          if self.dirty_since.is_none() {
            self.dirty_since = Some(now);
          }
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

  /// Next timer deadline for coalesced frame emission or ACK timeout retransmission.
  #[must_use]
  pub fn next_flush_at(&self) -> Option<Instant> {
    // While holding for a synchronized redraw the only useful deadline is the end of the window;
    // returning the (already past) coalesce deadline would spin the session loop at the clamp.
    if let Some(since) = self.sync_hold_since
      && !self.sync_hold_expired
      && self.current.has_mode(term_mode::SYNC_OUTPUT)
    {
      return Some(since + SYNC_OUTPUT_HOLD_MAX);
    }
    if let Some(since) = self.dirty_since {
      let coalesce_at = since + COALESCE_DELAY;
      if self.acked_num == self.last_sent_num {
        return Some(coalesce_at);
      }
      let paced_at = self
        .last_sent_at
        .map_or(coalesce_at, |t| t + send_interval(self.last_rtt_us));
      return Some(coalesce_at.max(paced_at));
    }
    if self.acked_num < self.cur_num {
      return self.last_sent_at.map(|t| t + ack_timeout(self.last_rtt_us));
    }
    None
  }

  fn pick_assumed_base(
    sent_li: &VecDeque<Snapshot>,
    acked_num: u64,
    now: Instant,
    rtt_us: u64,
  ) -> Option<&Snapshot> {
    let acked = sent_li
      .iter()
      .rev()
      .find(|s| s.num == acked_num)
      .or_else(|| sent_li.front())?;
    let timeout = ack_timeout(rtt_us);
    let max_chain_age = timeout.saturating_mul(2);
    // Bound total unacked chain age so a dropped early frame falls back even under nonstop typing.
    let oldest_unacked_exceeded = sent_li
      .iter()
      .find(|s| s.num > acked.num)
      .is_some_and(|s| now.saturating_duration_since(s.sent_at) >= max_chain_age);
    if oldest_unacked_exceeded {
      return Some(acked);
    }
    sent_li
      .iter()
      .rev()
      .find(|s| s.num > acked.num && now.saturating_duration_since(s.sent_at) < timeout)
      .or(Some(acked))
  }

  /// Emits fragmented state-sync datagrams if dirty past the coalesce/pacing gate or forced.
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
    // Kept for callers that still report link capacity; compression is now a fixed fast level.
    let _ = bw_bps;
    let eff_rtt = if rtt_us == 0 {
      DEFAULT_SSP_RTT_US
    } else {
      rtt_us
    };
    self.last_rtt_us = eff_rtt;

    let dirty = self.cur_num != self.last_sent_num || self.exit_code.is_some();
    let timeout = ack_timeout(eff_rtt);
    let resend_due = self.acked_num < self.cur_num
      && self
        .last_sent_at
        .is_some_and(|t| now.saturating_duration_since(t) >= timeout);

    // A terminal in synchronized-output mode is halfway through one logical redraw; emitting a
    // frame now would tear Neovim/Zellij in half. A retransmission is not a new redraw and must
    // never wait, and the hold is capped so an application that forgets `?2026l` cannot freeze
    // the session: once a window expires the rest of that episode is sent without holding.
    if !self.current.has_mode(term_mode::SYNC_OUTPUT) {
      self.sync_hold_since = None;
      self.sync_hold_expired = false;
    } else if !force_sync && dirty && !resend_due && !self.sync_hold_expired {
      match self.sync_hold_since {
        None => {
          self.sync_hold_since = Some(now);
          return Vec::new();
        }
        Some(since) if now.saturating_duration_since(since) < SYNC_OUTPUT_HOLD_MAX => {
          return Vec::new();
        }
        Some(_) => self.sync_hold_expired = true,
      }
    }

    if !force_sync {
      if !dirty && !resend_due {
        return Vec::new();
      }
      if dirty && !resend_due {
        if let Some(since) = self.dirty_since
          && now.saturating_duration_since(since) < COALESCE_DELAY
        {
          return Vec::new();
        }
        if self.acked_num < self.last_sent_num
          && self
            .last_sent_at
            .is_some_and(|t| now.saturating_duration_since(t) < send_interval(eff_rtt))
        {
          return Vec::new();
        }
      }
    }

    let base_snap = Self::pick_assumed_base(&self.sent_li, self.acked_num, now, eff_rtt);
    let (mut old_num, base_screen) = match base_snap {
      Some(snap) => (snap.num, Some(&snap.screen)),
      None => (0, None),
    };
    let throwaway_num = self.sent_li.front().map_or(0, |s| s.num);

    if let Err(err) = encode_diff_to_vec(base_screen, &self.current, &mut self.diff_buf) {
      // Keep `dirty_since` so the next tick retries; shipping an empty diff would desynchronise
      // the client while the host already advanced its frame number.
      log::warn!("bbb-term: diff encode failed: {err}");
      return Vec::new();
    }
    // Mosh-style prospective resend: the client is guaranteed to hold the acked screen, so when a
    // diff from there is barely larger than the optimistic one, prefer it. A single lost frame
    // then no longer forces the client to drop the next incremental frame and wait a full RTO.
    if old_num != self.acked_num
      && let Some(acked_snap) = self.sent_li.iter().find(|s| s.num == self.acked_num)
      && encode_diff_to_vec(
        Some(&acked_snap.screen),
        &self.current,
        &mut self.ack_diff_buf,
      )
      .is_ok()
      && self.ack_diff_buf.len() <= self.diff_buf.len() + PROSPECTIVE_SLACK
    {
      old_num = self.acked_num;
      mem::swap(&mut self.diff_buf, &mut self.ack_diff_buf);
    }
    // Screen diffs are latency-sensitive and often consist of long runs of identical prompt
    // rows. The adaptive planner can pick a high mzstd level for such a diff, and mzstd's lazy
    // binary-tree match finder degrades catastrophically (minutes of CPU, no frame emitted) on
    // those runs. A fixed fastest level is linear, still compresses terminal diffs, and keeps
    // the session responsive.
    let env_opt = if self.diff_buf.len() >= COMPRESS_MIN_BYTES {
      let env = autozstd::encode(&self.diff_buf, Level::Fastest);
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
    let frame_ref = HostFrameRef {
      new_num,
      old_num,
      throwaway_num,
      echo_ack: self.echo_ack,
      exit_code: self.exit_code,
      compressed,
      diff_payload,
    };
    if let Err(err) = encode_buf_with(&mut self.frame_buf, ENCODE_BUF_MIN, |w| {
      write_host_frame(w, &frame_ref)
    }) {
      log::warn!("bbb-term: frame encode failed: {err}");
      return Vec::new();
    }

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
        sent_at: now,
        screen: self.current.clone(),
      });
    } else if let Some(last) = self.sent_li.back_mut() {
      last.sent_at = now;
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

/// One partially reassembled frame.
#[derive(Default)]
struct FragSlot {
  frame_num: u64,
  frag_cnt: u16,
  part_li: Vec<Option<Vec<u8>>>,
  got_cnt: u16,
  total_bytes: usize,
}

impl FragSlot {
  fn start(&mut self, frame_num: u64, frag_cnt: u16) {
    self.frame_num = frame_num;
    self.frag_cnt = frag_cnt;
    self.got_cnt = 0;
    self.total_bytes = 0;
    // Allocated lazily on the first fragment of this slot, and bounded by `MAX_FRAG_CNT`, so a
    // forged header cannot amplify a 12-byte datagram into a large allocation.
    self.part_li.clear();
    self.part_li.resize(usize::from(frag_cnt), None);
  }

  fn clear(&mut self) {
    self.frame_num = 0;
    self.frag_cnt = 0;
    self.got_cnt = 0;
    self.total_bytes = 0;
    self.part_li.clear();
  }
}

/// Fragment reassembler with zero-copy pass-through for single-fragment frames (~95% of traffic).
///
/// Frames arrive interleaved when several paths carry the session, so a small set of slots keeps
/// a late fragment of frame `N` from being discarded by an early fragment of frame `N+1`.
#[derive(Default)]
struct FragAssembler {
  slot_li: [FragSlot; FRAG_SLOT_CNT],
}

impl FragAssembler {
  fn push<'a>(
    &mut self,
    pkt: &'a [u8],
    has_synced: bool,
    applied_num: u64,
  ) -> Result<Option<Cow<'a, [u8]>>> {
    if pkt.len() < FRAG_HDR_LEN {
      return Err(Error::InvalidFrame);
    }
    let frame_num = u64::from_be_bytes(pkt[..8].try_into().map_err(|_| Error::InvalidFrame)?);
    let frag_idx = u16::from_be_bytes(pkt[8..10].try_into().map_err(|_| Error::InvalidFrame)?);
    let frag_cnt = u16::from_be_bytes(pkt[10..12].try_into().map_err(|_| Error::InvalidFrame)?);
    if frag_cnt == 0 || frag_idx >= frag_cnt || frag_cnt > MAX_FRAG_CNT {
      return Err(Error::InvalidFrame);
    }
    if has_synced && frame_num <= applied_num {
      return Ok(None);
    }
    if frag_cnt == 1 && frag_idx == 0 {
      return Ok(Some(Cow::Borrowed(&pkt[FRAG_HDR_LEN..])));
    }

    let slot_idx = match self
      .slot_li
      .iter()
      .position(|s| s.frag_cnt > 0 && s.frame_num == frame_num)
    {
      Some(idx) => {
        if self.slot_li[idx].frag_cnt != frag_cnt {
          return Err(Error::InvalidFrame);
        }
        idx
      }
      None => {
        let idx = match self.slot_li.iter().position(|s| s.frag_cnt == 0) {
          Some(idx) => idx,
          // All slots are busy: drop the oldest frame rather than the newest one.
          None => (0..FRAG_SLOT_CNT)
            .min_by_key(|&i| self.slot_li[i].frame_num)
            .unwrap_or(0),
        };
        self.slot_li[idx].start(frame_num, frag_cnt);
        idx
      }
    };

    let slot = &mut self.slot_li[slot_idx];
    let pos = usize::from(frag_idx);
    if slot.part_li[pos].is_none() {
      let chunk = &pkt[FRAG_HDR_LEN..];
      let next_total = slot.total_bytes.saturating_add(chunk.len());
      if next_total > MAX_PAYLOAD_BYTES {
        slot.clear();
        return Err(Error::InvalidFrame);
      }
      slot.total_bytes = next_total;
      slot.part_li[pos] = Some(chunk.to_vec());
      slot.got_cnt += 1;
    }
    if slot.got_cnt < slot.frag_cnt {
      return Ok(None);
    }
    let mut out = Vec::with_capacity(slot.total_bytes);
    for chunk in slot.part_li.drain(..).flatten() {
      out.extend_from_slice(&chunk);
    }
    slot.clear();
    Ok(Some(Cow::Owned(out)))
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
    codec_encode_to_vec(&msg, 256).ok().map(Bytes::from)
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

    let decompressed_owned;
    let raw: &[u8] = if frame.compressed {
      decompressed_owned = decode_limit(frame.diff_payload, MAX_PAYLOAD_BYTES)?;
      &decompressed_owned
    } else {
      frame.diff_payload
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

fn fragment_payload(frame_num: u64, data: &[u8], max_dgram: usize) -> Vec<Bytes> {
  let body_cap = max_dgram.saturating_sub(FRAG_HDR_LEN).max(MIN_FRAG_BODY);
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
