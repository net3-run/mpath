use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use unicode_width::UnicodeWidthChar;

use crate::{
  cell::{Cell, Color, attr},
  grid::{Screen, term_mode},
};

const SRTT_TRIGGER_LOW: Duration = Duration::from_millis(20);
const SRTT_TRIGGER_HIGH: Duration = Duration::from_millis(30);
const FLAG_TRIGGER_LOW: Duration = Duration::from_millis(50);
const FLAG_TRIGGER_HIGH: Duration = Duration::from_millis(80);
const GLITCH_THRESHOLD: Duration = Duration::from_millis(250);
const GLITCH_FLAG_THRESHOLD: Duration = Duration::from_secs(5);
const GLITCH_REPAIR_MIN_INTERVAL: Duration = Duration::from_millis(150);
const GLITCH_REPAIR_CNT: u32 = 10;
const MAX_PREDICT_CELL_CNT: usize = 256;
const MAX_PREDICT_CURSOR_CNT: usize = 256;
/// Kitty keyboard flag "report all keys as escape codes" (bit 3). Only this flag turns
/// plain typing into escape sequences, so only it makes local echo unpredictable: the
/// milder flags (disambiguate, event types, alternate keys) keep sending literal text,
/// and modern fish enables exactly those (`CSI = 5 u`) on every prompt.
const KITTY_ESC_KEY_FLAG: u16 = 1 << 3;
/// Matrix-style status bar: black glyphs on bright green.
const BANNER_FG: u8 = 0;
const BANNER_BG: u8 = 10;

/// Whether a typed character can be inferred from the raw input byte stream.
///
/// A full-screen app, application-cursor mode or Kitty escape-code reporting all hide the
/// literal text from us, so prediction has to stay off; anything else is safe to echo.
fn echo_visible(screen: &Screen) -> bool {
  !screen.is_alt_screen()
    && !screen.has_mode(term_mode::APP_CURSOR)
    && screen.kbd_flags() & KITTY_ESC_KEY_FLAG == 0
}

/// User-selectable local echo prediction policy (matches Mosh `--predict`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PredictMode {
  #[default]
  Adaptive,
  Always,
  Never,
  Experimental,
}

impl PredictMode {
  #[must_use]
  pub fn parse(raw: &str) -> Option<Self> {
    match raw {
      "adaptive" => Some(Self::Adaptive),
      "always" => Some(Self::Always),
      "never" => Some(Self::Never),
      "experimental" => Some(Self::Experimental),
      _ => None,
    }
  }
}

#[derive(Clone, Debug)]
struct PredictedCell {
  row: u16,
  col: u16,
  ch: char,
  orig_ch: char,
  width: u8,
  expire_seq: u64,
  epoch: u64,
  created_at: Instant,
  blank: bool,
}

#[derive(Clone, Debug)]
struct PredictedCursor {
  row: u16,
  col: u16,
  expire_seq: u64,
  epoch: u64,
  created_at: Instant,
}

/// Optional status banner overlaid on top row during network interruption/reconnection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusBanner {
  pub text: String,
}

/// Bounded O(1)-amortized local echo prediction engine and network status overlay.
pub struct PredictionEngine {
  mode: PredictMode,
  utf8_buf: [u8; 4],
  utf8_len: u8,
  utf8_need: u8,
  esc_pending: bool,
  csi_pending: bool,
  csi_has_param: bool,
  prediction_epoch: u64,
  confirmed_epoch: u64,
  cell_li: VecDeque<PredictedCell>,
  cursor_li: VecDeque<PredictedCursor>,
  srtt_trigger: bool,
  flagging: bool,
  glitch_trigger: u32,
  last_quick_confirm: Option<Instant>,
  last_height: u16,
  last_width: u16,
}

impl PredictionEngine {
  #[must_use]
  pub fn new(mode: PredictMode) -> Self {
    Self {
      mode,
      utf8_buf: [0; 4],
      utf8_len: 0,
      utf8_need: 0,
      esc_pending: false,
      csi_pending: false,
      csi_has_param: false,
      prediction_epoch: 1,
      confirmed_epoch: 0,
      cell_li: VecDeque::new(),
      cursor_li: VecDeque::new(),
      srtt_trigger: false,
      flagging: false,
      glitch_trigger: 0,
      last_quick_confirm: None,
      last_height: 0,
      last_width: 0,
    }
  }

  /// Updates SRTT-based adaptive prediction and underline flagging thresholds.
  pub fn update_srtt(&mut self, srtt: Duration) {
    if srtt > SRTT_TRIGGER_HIGH {
      self.srtt_trigger = true;
    } else if !srtt.is_zero() && srtt <= SRTT_TRIGGER_LOW {
      self.srtt_trigger = false;
    }
    if srtt > FLAG_TRIGGER_HIGH {
      self.flagging = true;
    } else if !srtt.is_zero() && srtt <= FLAG_TRIGGER_LOW {
      self.flagging = false;
    }
  }

  /// Highest host-confirmed prediction epoch, exposed for diagnostics and tests.
  #[must_use]
  pub const fn confirmed_epoch(&self) -> u64 {
    self.confirmed_epoch
  }

  #[must_use]
  pub fn is_active(&self) -> bool {
    match self.mode {
      PredictMode::Never => false,
      PredictMode::Always | PredictMode::Experimental => true,
      PredictMode::Adaptive => self.srtt_trigger || self.glitch_trigger > 0,
    }
  }

  pub fn reset(&mut self) {
    self.cell_li.clear();
    self.cursor_li.clear();
    self.esc_pending = false;
    self.csi_pending = false;
    self.csi_has_param = false;
    self.utf8_len = 0;
    self.utf8_need = 0;
    self.prediction_epoch = self.confirmed_epoch.saturating_add(1);
  }

  fn current_cursor(&self, base: &Screen) -> (u16, u16) {
    self
      .cursor_li
      .back()
      .map_or((base.cursor.row, base.cursor.col), |c| (c.row, c.col))
  }

  fn push_cell(&mut self, pred: PredictedCell) {
    if self.cell_li.len() >= MAX_PREDICT_CELL_CNT {
      self.cell_li.pop_front();
    }
    self.cell_li.push_back(pred);
  }

  fn push_cursor(&mut self, cur: PredictedCursor) {
    if self.cursor_li.len() >= MAX_PREDICT_CURSOR_CNT {
      self.cursor_li.pop_front();
    }
    self.cursor_li.push_back(cur);
  }

  fn become_tentative(&mut self) {
    let tentative = self.confirmed_epoch.saturating_add(2);
    if self.prediction_epoch < tentative {
      self.prediction_epoch = tentative;
    }
  }

  fn base_char_at(base: &Screen, row: u16, col: u16) -> char {
    if row < base.rows && col < base.cols {
      base.row(usize::from(row)).cell_li[usize::from(col)].ch
    } else {
      ' '
    }
  }

  fn backspace_width(&self, base: &Screen, row: u16, col: u16) -> u8 {
    let prev_col = col - 1;
    if let Some(pred) = self
      .cell_li
      .iter()
      .rev()
      .find(|p| p.row == row && (p.col == prev_col || (p.width == 2 && p.col + 1 == prev_col)))
    {
      if !pred.blank && pred.width == 2 && pred.col + 2 == col && col >= 2 {
        return 2;
      }
      return 1;
    }
    if row < base.rows
      && prev_col < base.cols
      && base.row(usize::from(row)).cell_li[usize::from(prev_col)].is_wide_cont()
      && col >= 2
    {
      return 2;
    }
    1
  }

  /// Processes newly typed local bytes against `base` screen and `user_seq`.
  pub fn on_user_bytes(&mut self, bytes: &[u8], base: &Screen, user_seq: u64, now: Instant) {
    if self.mode == PredictMode::Never {
      return;
    }
    if base.rows != self.last_height || base.cols != self.last_width {
      self.last_height = base.rows;
      self.last_width = base.cols;
      self.reset();
    }
    if self.mode != PredictMode::Experimental && !echo_visible(base) {
      self.reset();
      return;
    }

    for &b in bytes {
      if self.utf8_need > 0 {
        if (b & 0xC0) == 0x80 {
          let idx = usize::from(self.utf8_len);
          self.utf8_buf[idx] = b;
          self.utf8_len += 1;
          if self.utf8_len == self.utf8_need {
            let len = usize::from(self.utf8_len);
            self.utf8_len = 0;
            self.utf8_need = 0;
            if let Ok(s) = str::from_utf8(&self.utf8_buf[..len])
              && let Some(ch) = s.chars().next()
            {
              self.predict_char(ch, base, user_seq, now);
            }
          }
          continue;
        }
        self.utf8_len = 0;
        self.utf8_need = 0;
      }

      if self.csi_pending {
        if (0x20..=0x3F).contains(&b) {
          self.csi_has_param = true;
          continue;
        }
        self.csi_pending = false;
        let has_param = self.csi_has_param;
        self.csi_has_param = false;
        let (r, mut c) = self.current_cursor(base);
        match b {
          b'C' if !has_param => {
            if c + 1 < base.cols {
              c += 1;
            }
            self.push_cursor(PredictedCursor {
              row: r,
              col: c,
              expire_seq: user_seq,
              epoch: self.prediction_epoch,
              created_at: now,
            });
          }
          b'D' if !has_param => {
            c = c.saturating_sub(1);
            self.push_cursor(PredictedCursor {
              row: r,
              col: c,
              expire_seq: user_seq,
              epoch: self.prediction_epoch,
              created_at: now,
            });
          }
          // Mouse reports and focus events do not touch the text.
          b'M' | b'm' | b'I' | b'O' => {}
          // Everything else edits or moves the line in a way local echo cannot mirror, so the
          // overlay has to stop being authoritative (`~` covers Delete/Home/End/PageUp and `u` is
          // the Kitty keyboard form).
          _ => self.become_tentative(),
        }
        continue;
      }

      if self.esc_pending {
        self.esc_pending = false;
        if b == b'[' || b == b'O' {
          self.csi_pending = true;
          self.csi_has_param = false;
        } else {
          self.become_tentative();
        }
        continue;
      }

      match b {
        0x1B => self.esc_pending = true,
        0x0D | 0x0A => {
          let (r, _) = self.current_cursor(base);
          let next_r = if r + 1 < base.rows { r + 1 } else { r };
          self.become_tentative();
          self.push_cursor(PredictedCursor {
            row: next_r,
            col: 0,
            expire_seq: user_seq,
            epoch: self.prediction_epoch,
            created_at: now,
          });
        }
        0x7F | 0x08 => {
          let (r, c) = self.current_cursor(base);
          if c > 0 {
            let bw = self.backspace_width(base, r, c);
            let target_col = c - u16::from(bw);
            let orig_ch = Self::base_char_at(base, r, target_col);
            self.push_cell(PredictedCell {
              row: r,
              col: target_col,
              ch: ' ',
              orig_ch,
              width: bw,
              expire_seq: user_seq,
              epoch: self.prediction_epoch,
              created_at: now,
              blank: true,
            });
            self.push_cursor(PredictedCursor {
              row: r,
              col: target_col,
              expire_seq: user_seq,
              epoch: self.prediction_epoch,
              created_at: now,
            });
          }
        }
        0x20..=0x7E => self.predict_char(char::from(b), base, user_seq, now),
        0xC0..=0xF7 => {
          let need = if (b & 0xE0) == 0xC0 {
            2
          } else if (b & 0xF0) == 0xE0 {
            3
          } else {
            4
          };
          self.utf8_buf[0] = b;
          self.utf8_len = 1;
          self.utf8_need = need;
        }
        _ => self.become_tentative(),
      }
    }
  }

  fn predict_char(&mut self, ch: char, base: &Screen, user_seq: u64, now: Instant) {
    let w = ch.width().unwrap_or(0);
    if w == 0 {
      return;
    }
    let width = if w >= 2 { 2u8 } else { 1u8 };
    let (mut r, mut c) = self.current_cursor(base);
    if usize::from(c) + usize::from(width) > usize::from(base.cols) {
      if r + 1 < base.rows {
        r += 1;
        c = 0;
      } else {
        self.become_tentative();
        return;
      }
    }
    let orig_ch = Self::base_char_at(base, r, c);
    self.push_cell(PredictedCell {
      row: r,
      col: c,
      ch,
      orig_ch,
      width,
      expire_seq: user_seq,
      epoch: self.prediction_epoch,
      created_at: now,
      blank: false,
    });
    let next_c = (c + u16::from(width)).min(base.cols - 1);
    self.push_cursor(PredictedCursor {
      row: r,
      col: next_c,
      expire_seq: user_seq,
      epoch: self.prediction_epoch,
      created_at: now,
    });
  }

  /// Reconciles pending predictions in O(1) amortized `pop_front` order against
  /// the newly confirmed host screen and `echo_ack`.
  pub fn cull(&mut self, base: &Screen, echo_ack: u64, now: Instant) {
    if self.cell_li.is_empty() && self.cursor_li.is_empty() {
      return;
    }
    let mut mismatch = false;
    let mut any_glitch = false;
    let mut max_confirmed_cell_epoch = self.confirmed_epoch;

    while let Some(front) = self.cell_li.front() {
      if echo_ack < front.expire_seq {
        break;
      }
      let pred = self.cell_li.pop_front().expect("checked front");
      if now.saturating_duration_since(pred.created_at) >= GLITCH_THRESHOLD {
        any_glitch = true;
      }
      if pred.row >= base.rows || pred.col >= base.cols {
        mismatch = true;
        continue;
      }
      let row = base.row(usize::from(pred.row));
      let c = usize::from(pred.col);
      let actual = &row.cell_li[c];
      let matched = if pred.blank {
        actual.ch == ' ' && (pred.width < 2 || row.cell_li.get(c + 1).is_some_and(|n| n.ch == ' '))
      } else {
        actual.ch == pred.ch
      };
      if matched {
        // Only a cell whose content really changed proves the host applied the edit. A predicted
        // blank matches an already-blank cell, which is exactly what a password prompt looks like:
        // crediting it would confirm the epoch and start echoing the secret in clear text.
        if pred.ch != pred.orig_ch {
          if pred.epoch > max_confirmed_cell_epoch {
            max_confirmed_cell_epoch = pred.epoch;
          }
          if self.glitch_trigger > 0
            && self
              .last_quick_confirm
              .is_none_or(|t| now.saturating_duration_since(t) >= GLITCH_REPAIR_MIN_INTERVAL)
          {
            self.last_quick_confirm = Some(now);
            self.glitch_trigger = self.glitch_trigger.saturating_sub(1);
          }
        }
      } else {
        mismatch = true;
      }
    }

    let mut confirmed_cursor_opt: Option<(u16, u16, u64)> = None;
    while let Some(front) = self.cursor_li.front() {
      if echo_ack < front.expire_seq {
        break;
      }
      let cur = self.cursor_li.pop_front().expect("checked front");
      if now.saturating_duration_since(cur.created_at) >= GLITCH_THRESHOLD {
        any_glitch = true;
      }
      confirmed_cursor_opt = Some((cur.row, cur.col, cur.epoch));
    }

    if let Some((row, col, cur_epoch)) = confirmed_cursor_opt {
      // A cursor that happens to match proves nothing when a cell already mismatched: a password
      // prompt keeps the cursor exactly where we predicted while showing none of the text.
      if row != base.cursor.row || col != base.cursor.col || mismatch {
        mismatch = true;
      } else {
        self.confirmed_epoch = self
          .confirmed_epoch
          .max(max_confirmed_cell_epoch)
          .max(cur_epoch);
      }
    } else if !mismatch {
      self.confirmed_epoch = self.confirmed_epoch.max(max_confirmed_cell_epoch);
    }

    if let Some(front) = self.cell_li.front()
      && now.saturating_duration_since(front.created_at) >= GLITCH_THRESHOLD
    {
      any_glitch = true;
    }
    if let Some(front) = self.cursor_li.front()
      && now.saturating_duration_since(front.created_at) >= GLITCH_THRESHOLD
    {
      any_glitch = true;
    }

    if any_glitch {
      self.glitch_trigger = GLITCH_REPAIR_CNT;
    }
    if mismatch {
      // Mismatch (e.g. password prompt with no echo) suppresses future tentative epochs until confirmed.
      self.cell_li.clear();
      self.cursor_li.clear();
      self.prediction_epoch = self.confirmed_epoch.saturating_add(2);
    }
  }

  fn can_overlay_predictions(&self, screen: &Screen) -> bool {
    self.is_active() && (self.mode == PredictMode::Experimental || echo_visible(screen))
  }

  /// Returns whether applying predictions or status banner would mutate `base`.
  #[must_use]
  pub fn has_overlay(&self, base: &Screen, banner_opt: Option<&StatusBanner>) -> bool {
    banner_opt.is_some()
      || (self.can_overlay_predictions(base)
        && (!self.cell_li.is_empty() || !self.cursor_li.is_empty()))
  }

  /// Renders active confirmed-epoch predictions and optional network status bar onto `view`.
  pub fn apply_overlay(&self, view: &mut Screen, banner_opt: Option<&StatusBanner>, now: Instant) {
    if self.can_overlay_predictions(view) {
      let cols = view.cols;
      let rows_len = view.rows;
      let confirmed_epoch = self.confirmed_epoch;
      let rev = if self.cell_li.is_empty() {
        0
      } else {
        view.next_gen()
      };
      for pred in &self.cell_li {
        if pred.epoch > confirmed_epoch.saturating_add(1) {
          continue;
        }
        if pred.row >= rows_len || pred.col >= cols {
          continue;
        }
        let underline =
          self.flagging || now.saturating_duration_since(pred.created_at) >= GLITCH_FLAG_THRESHOLD;
        let row = view.row_mut(usize::from(pred.row));
        let c = usize::from(pred.col);
        let cur_cell = row.cell_li[c];
        let mut new_attr = cur_cell.attr & !attr::WIDE_CONT;
        if underline && !pred.blank {
          new_attr |= attr::UNDERLINE;
        }
        if pred.blank {
          row.set_cell(c, Cell::blank_with(cur_cell.fg, cur_cell.bg, new_attr));
          if pred.width == 2 && c + 1 < usize::from(cols) {
            row.set_cell(c + 1, Cell::blank_with(cur_cell.fg, cur_cell.bg, new_attr));
          }
        } else if pred.width == 2 && c + 1 < usize::from(cols) {
          row.set_cell(c, Cell::new(pred.ch, cur_cell.fg, cur_cell.bg, new_attr, 2));
          row.set_cell(
            c + 1,
            Cell::new(' ', cur_cell.fg, cur_cell.bg, new_attr | attr::WIDE_CONT, 0),
          );
        } else {
          row.set_cell(c, Cell::new(pred.ch, cur_cell.fg, cur_cell.bg, new_attr, 1));
        }
        row.mark_dirty(rev);
      }
      if let Some(cur) = self.cursor_li.back()
        && cur.epoch <= confirmed_epoch.saturating_add(1)
        && cur.row < rows_len
        && cur.col < cols
      {
        view.cursor.row = cur.row;
        view.cursor.col = cur.col;
      }
    }

    if let Some(banner) = banner_opt
      && view.rows > 0
      && view.cols > 0
    {
      let cols = usize::from(view.cols);
      let fg = Color::indexed(BANNER_FG).0;
      let bg = Color::indexed(BANNER_BG).0;
      let bar_attr = attr::NONE;
      let rev = view.next_gen();
      let row = view.row_mut(0);
      row.reset(Cell::blank_with(fg, bg, bar_attr), rev);
      let mut col = 0usize;
      for ch in banner.text.chars() {
        let w = ch.width().unwrap_or(0);
        if w == 0 {
          continue;
        }
        if col + w > cols {
          break;
        }
        if w == 2 && col + 1 < cols {
          row.set_cell(col, Cell::new(ch, fg, bg, bar_attr, 2));
          row.set_cell(
            col + 1,
            Cell::new(' ', fg, bg, bar_attr | attr::WIDE_CONT, 0),
          );
        } else {
          row.set_cell(col, Cell::new(ch, fg, bg, bar_attr, 1));
        }
        col += w;
      }
      row.mark_dirty(rev);
      if view.cursor.row == 0 {
        view.set_mode(term_mode::CURSOR_VISIBLE, false);
      }
    }
  }
}
