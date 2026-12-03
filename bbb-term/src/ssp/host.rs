use std::{
  collections::VecDeque,
  mem,
  time::{Duration, Instant},
};

use autozstd::{Level, Type};
use bytes::{Bytes, BytesMut};

use super::{
  COALESCE_DELAY, COMPRESS_MIN_BYTES, DEFAULT_SSP_RTT_US, FRAG_HDR_LEN, MAX_HOST_SNAPSHOT_CNT,
  MIN_FRAG_BODY, PROSPECTIVE_MAX_BYTES, SYNC_OUTPUT_HOLD_MAX, Snapshot, UserAction, UserEvent,
  UserMsg, ack_timeout,
  frame::{FrameCodec, HostFrameRef, write_host_frame},
  prospective_preferred, send_interval,
};
use crate::{
  bufencode::{ENCODE_BUF_MIN, encode_buf_with},
  diff::encode_diff_to_vec,
  fdict::DictEncoder,
  grid::{Screen, term_mode},
  parser::VtParser,
};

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
  /// Smoothed RTT variation used by the retransmission timer.
  rtt_var_us: u64,
  diff_buf: Vec<u8>,
  /// Scratch buffer for the prospective (acked-base) diff.
  ack_diff_buf: Vec<u8>,
  /// Reused zstd envelope for the compressed diff payload.
  zstd_buf: Vec<u8>,
  /// Session dictionary trainer and encoder; also owns the announcement buffer.
  fdict: DictEncoder,
  /// Payload buffer for the dictionary announcement frame.
  dict_buf: Vec<u8>,
  /// Frame number that announced the current dictionary, once it was sent.
  dict_from_num: Option<u64>,
  /// When that announcement frame was emitted, for one-shot re-request on loss.
  dict_intro_at: Option<Instant>,
  /// Emitted frame count per [`FrameCodec`] tag, for diagnostics and tests.
  codec_cnt: [u64; 4],
  frame_buf: Vec<u8>,
  /// Single allocation holding every fragment of the current frame; each fragment is split off
  /// zero-copy with its 12-byte header written in place.
  frag_buf: BytesMut,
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
      rtt_var_us: DEFAULT_SSP_RTT_US / 2,
      diff_buf: Vec::with_capacity(ENCODE_BUF_MIN),
      ack_diff_buf: Vec::with_capacity(ENCODE_BUF_MIN),
      zstd_buf: Vec::with_capacity(ENCODE_BUF_MIN),
      fdict: DictEncoder::new(),
      dict_buf: Vec::with_capacity(ENCODE_BUF_MIN),
      dict_from_num: None,
      dict_intro_at: None,
      codec_cnt: [0; 4],
      frame_buf: Vec::with_capacity(ENCODE_BUF_MIN),
      frag_buf: BytesMut::with_capacity(ENCODE_BUF_MIN),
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
      if self
        .dict_from_num
        .is_some_and(|announced| self.acked_num >= announced)
      {
        self.fdict.mark_acked();
        self.dict_intro_at = None;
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
          // Collapse a run of resizes into one PTY notification: only the final absolute size
          // matters, and a storm otherwise costs one ioctl per intermediate size.
          match action_li.last_mut() {
            Some(UserAction::Resize {
              col_cnt: last_col,
              row_cnt: last_row,
            }) => {
              *last_col = *col_cnt;
              *last_row = *row_cnt;
            }
            _ => action_li.push(UserAction::Resize {
              col_cnt: *col_cnt,
              row_cnt: *row_cnt,
            }),
          }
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
      return self.last_sent_at.map(|t| t + ack_timeout(self.rtt_var_us));
    }
    None
  }

  fn pick_assumed_base(
    sent_li: &VecDeque<Snapshot>,
    acked_num: u64,
    now: Instant,
    timeout: Duration,
  ) -> Option<&Snapshot> {
    let acked = sent_li
      .iter()
      .rev()
      .find(|s| s.num == acked_num)
      .or_else(|| sent_li.front())?;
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
  ///
  /// [`Self::frame_codec_cnt`] reports how many of those frames used the session dictionary.
  pub fn poll_frame_li(
    &mut self,
    now: Instant,
    max_dgram_payload: usize,
    force_sync: bool,
  ) -> Vec<Bytes> {
    self.poll_frame_li_with_net(now, max_dgram_payload, force_sync, DEFAULT_SSP_RTT_US)
  }

  /// Emits fragmented state-sync datagrams with the live link RTT (`rtt_us`).
  pub fn poll_frame_li_with_net(
    &mut self,
    now: Instant,
    max_dgram_payload: usize,
    force_sync: bool,
    rtt_us: u64,
  ) -> Vec<Bytes> {
    let mut out = Vec::new();
    self.poll_frame_into(&mut out, now, max_dgram_payload, force_sync, rtt_us);
    out
  }

  /// Emits fragmented state-sync datagrams into `out`, clearing it first. Callers that emit at a
  /// high rate should keep one `Vec<Bytes>` and drain it, so the hot path allocates neither the
  /// fragment vector nor the per-frame scratch buffers.
  pub fn poll_frame_into(
    &mut self,
    out: &mut Vec<Bytes>,
    now: Instant,
    max_dgram_payload: usize,
    force_sync: bool,
    rtt_us: u64,
  ) {
    out.clear();
    let eff_rtt = if rtt_us == 0 {
      DEFAULT_SSP_RTT_US
    } else {
      rtt_us
    };
    self.observe_rtt(eff_rtt);

    let dirty = self.cur_num != self.last_sent_num || self.exit_code.is_some();
    let timeout = ack_timeout(self.rtt_var_us);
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
          return;
        }
        Some(since) if now.saturating_duration_since(since) < SYNC_OUTPUT_HOLD_MAX => {
          return;
        }
        Some(_) => self.sync_hold_expired = true,
      }
    }

    if !force_sync {
      if !dirty && !resend_due {
        return;
      }
      if dirty && !resend_due {
        if let Some(since) = self.dirty_since
          && now.saturating_duration_since(since) < COALESCE_DELAY
        {
          return;
        }
        if self.acked_num < self.last_sent_num
          && self
            .last_sent_at
            .is_some_and(|t| now.saturating_duration_since(t) < send_interval(eff_rtt))
        {
          return;
        }
      }
    }

    // The announcement carries the whole dictionary, so it must never ride on every frame while
    // an ack is delayed. It is sent once; if its ack window expires the frame was lost, so drop
    // back to the acked base and re-announce from there instead of repeating the dictionary on
    // every in-flight frame.
    let intro_lost = !self.fdict.is_acked()
      && self
        .dict_intro_at
        .is_some_and(|at| now.saturating_duration_since(at) >= timeout);
    if intro_lost {
      self.fdict.reset_ack();
      self.dict_from_num = None;
      self.dict_intro_at = None;
    }
    let base_snap = if intro_lost {
      // Re-announcing on a base the peer provably holds makes the recovery frame applicable.
      self
        .sent_li
        .iter()
        .find(|s| s.num == self.acked_num)
        .or_else(|| self.sent_li.front())
    } else {
      Self::pick_assumed_base(&self.sent_li, self.acked_num, now, timeout)
    };
    let (mut old_num, base_screen) = match base_snap {
      Some(snap) => (snap.num, Some(&snap.screen)),
      None => (0, None),
    };
    let throwaway_num = self.sent_li.front().map_or(0, |s| s.num);

    if let Err(err) = encode_diff_to_vec(base_screen, &self.current, &mut self.diff_buf) {
      // Keep `dirty_since` so the next tick retries; shipping an empty diff would desynchronise
      // the client while the host already advanced its frame number.
      log::warn!("bbb-term: diff encode failed: {err}");
      return;
    }
    // Mosh-style prospective resend: the client is guaranteed to hold the acked screen, so when a
    // diff from there is barely larger than the optimistic one, prefer it. A single lost frame
    // then no longer forces the client to drop the next incremental frame and wait a full RTO.
    if self.diff_buf.len() < PROSPECTIVE_MAX_BYTES
      && old_num != self.acked_num
      && let Some(acked_snap) = self.sent_li.iter().find(|s| s.num == self.acked_num)
      && encode_diff_to_vec(
        Some(&acked_snap.screen),
        &self.current,
        &mut self.ack_diff_buf,
      )
      .is_ok()
      && prospective_preferred(self.ack_diff_buf.len(), self.diff_buf.len())
    {
      old_num = self.acked_num;
      mem::swap(&mut self.diff_buf, &mut self.ack_diff_buf);
    }
    let new_num = self.cur_num.max(self.last_sent_num + u64::from(force_sync));
    self.cur_num = new_num;

    // Screen diffs are latency-sensitive and often consist of long runs of identical prompt
    // rows. The adaptive planner can pick a high mzstd level for such a diff, and mzstd's lazy
    // binary-tree match finder degrades catastrophically (minutes of CPU, no frame emitted) on
    // those runs. A fixed fastest level is linear, still compresses terminal diffs, and keeps
    // the session responsive.
    //
    // A session dictionary may only back a diff whose base is the announcement frame or a later
    // one the peer reached through that announcement; otherwise it is handed the dictionary again.
    if self
      .dict_from_num
      .is_some_and(|announced| old_num < announced)
    {
      // The chosen base predates the frame that announced the dictionary, so the peer may not
      // hold it; hand it the dictionary again instead of assuming it landed.
      self.fdict.reset_ack();
      self.dict_from_num = None;
      self.dict_intro_at = None;
    }
    let dict_ready = self
      .dict_from_num
      .is_none_or(|announced| old_num >= announced);
    let mut codec = FrameCodec::Raw;
    // 0 = diff buffer, 1 = zstd envelope, 2 = announcement buffer.
    let mut src = 0u8;
    if self.diff_buf.len() >= COMPRESS_MIN_BYTES {
      let use_dict = dict_ready && self.fdict.observe(&self.diff_buf);
      let mut encoded = false;
      if use_dict {
        if self.fdict.should_announce() && self.dict_from_num.is_none() {
          if self.fdict.announce_into(&self.diff_buf, &mut self.dict_buf) {
            codec = FrameCodec::ZstdDictIntro;
            self.dict_from_num = Some(new_num);
            self.dict_intro_at = Some(now);
            src = 2;
            encoded = true;
          }
        } else if self.fdict.compress_into(&self.diff_buf, &mut self.zstd_buf) {
          codec = FrameCodec::ZstdDict;
          src = 1;
          encoded = true;
        }
      }
      if !encoded {
        let kind = autozstd::encode_into(&self.diff_buf, Level::Fastest, &mut self.zstd_buf);
        if kind == Type::Zstd && self.zstd_buf.len() < self.diff_buf.len() {
          codec = FrameCodec::Zstd;
          src = 1;
        }
      }
    }
    let diff_payload: &[u8] = match src {
      1 => self.zstd_buf.as_slice(),
      2 => self.dict_buf.as_slice(),
      _ => self.diff_buf.as_slice(),
    };
    let frame_ref = HostFrameRef {
      new_num,
      old_num,
      throwaway_num,
      echo_ack: self.echo_ack,
      exit_code: self.exit_code,
      codec,
      diff_payload,
    };
    if let Err(err) = encode_buf_with(&mut self.frame_buf, ENCODE_BUF_MIN, |w| {
      write_host_frame(w, &frame_ref)
    }) {
      log::warn!("bbb-term: frame encode failed: {err}");
      return;
    }
    self.codec_cnt[usize::from(codec.tag())] += 1;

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

    self.fragment_frame_into(out, new_num, max_dgram_payload);
  }

  /// Updates the smoothed RTT variation from a fresh RTT sample.
  fn observe_rtt(&mut self, sample_us: u64) {
    let sample = sample_us.max(1);
    let diff = sample.abs_diff(self.last_rtt_us);
    // RFC 6298-style EWMA: rttvar = 3/4 * rttvar + 1/4 * |sample - previous|.
    self.rtt_var_us = self.rtt_var_us.saturating_mul(3).saturating_add(diff) / 4;
    self.last_rtt_us = sample;
  }

  /// Splits `frame_buf` into wire fragments in one reusable allocation. Each fragment's 12-byte
  /// header is written in place and the tail keeps a cushion, so consecutive small frames do not
  /// allocate a packet buffer at all.
  fn fragment_frame_into(&mut self, out: &mut Vec<Bytes>, frame_num: u64, max_dgram: usize) {
    let body_cap = max_dgram.saturating_sub(FRAG_HDR_LEN).max(MIN_FRAG_BODY);
    let data_len = self.frame_buf.len();
    let frag_cnt_usize = data_len.div_ceil(body_cap).max(1);
    let Ok(frag_cnt) = u16::try_from(frag_cnt_usize) else {
      return;
    };
    let total = data_len.saturating_add(frag_cnt_usize.saturating_mul(FRAG_HDR_LEN));
    let mut buf = mem::take(&mut self.frag_buf);
    buf.clear();
    // Split-off fragments own their bytes; keep a cushion in the tail so the next small frame is
    // written into the same allocation instead of allocating again.
    let needed = total.saturating_add(ENCODE_BUF_MIN);
    if buf.capacity() < needed {
      buf.reserve(needed);
    }
    out.reserve(frag_cnt_usize);
    let mut off = 0;
    for idx in 0..frag_cnt_usize {
      let chunk_len = (data_len - off).min(body_cap);
      buf.resize(FRAG_HDR_LEN + chunk_len, 0);
      buf[..8].copy_from_slice(&frame_num.to_be_bytes());
      buf[8..10].copy_from_slice(&(idx as u16).to_be_bytes());
      buf[10..12].copy_from_slice(&frag_cnt.to_be_bytes());
      buf[FRAG_HDR_LEN..].copy_from_slice(&self.frame_buf[off..off + chunk_len]);
      off += chunk_len;
      out.push(buf.split_to(FRAG_HDR_LEN + chunk_len).freeze());
    }
    self.frag_buf = buf;
  }

  #[must_use]
  pub const fn current_screen(&self) -> &Screen {
    &self.current
  }

  /// Number of emitted frames per [`FrameCodec`] tag: `[raw, zstd, zstd+dict, dict intro]`.
  ///
  /// The dictionary only engages after it was trained, measured to shrink the next frame, and
  /// acknowledged by the client, so a healthy session shows one non-zero intro slot followed by
  /// dictionary frames when the traffic compresses better with it.
  #[must_use]
  pub const fn frame_codec_cnt(&self) -> [u64; 4] {
    self.codec_cnt
  }
}
