use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use crate::{
  bufencode::Utf8Acc,
  grid::{Screen, term_mode},
};

mod cull;
mod input;
mod render;
mod state;

use state::{PredictedCell, PredictedCursor};

const SRTT_TRIGGER_LOW: Duration = Duration::from_millis(20);
const SRTT_TRIGGER_HIGH: Duration = Duration::from_millis(30);
const FLAG_TRIGGER_LOW: Duration = Duration::from_millis(50);
const FLAG_TRIGGER_HIGH: Duration = Duration::from_millis(80);
const GLITCH_THRESHOLD: Duration = Duration::from_millis(250);
const GLITCH_FLAG_THRESHOLD: Duration = Duration::from_secs(5);
const GLITCH_REPAIR_MIN_INTERVAL: Duration = Duration::from_millis(150);
/// Non-glitch confirmations needed to clear a glitch trigger.
const GLITCH_REPAIR_CNT: u32 = 10;
/// A glitch this large also turns on underline flagging, not just display.
const GLITCH_REPAIR_DOUBLE: u32 = GLITCH_REPAIR_CNT * 2;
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

/// Optional status banner overlaid on top row during network interruption/reconnection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusBanner {
  pub text: String,
}

/// Bounded O(1)-amortized local echo prediction engine and network status overlay.
pub struct PredictionEngine {
  mode: PredictMode,
  utf8: Utf8Acc,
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
      utf8: Utf8Acc::default(),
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
  ///
  /// Turning prediction off is hysteretic: as long as any predicted cell or cursor is still
  /// waiting for confirmation, the low-SRTT sample is ignored, so a prediction is never swapped
  /// off mid-flight (which shows up as a visible flicker).
  pub fn update_srtt(&mut self, srtt: Duration) {
    if srtt > SRTT_TRIGGER_HIGH {
      self.srtt_trigger = true;
    } else if self.srtt_trigger
      && !srtt.is_zero()
      && srtt <= SRTT_TRIGGER_LOW
      && !self.has_pending()
    {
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

  /// Whether any prediction is still waiting for the host to confirm it (Mosh `active()`).
  #[must_use]
  fn has_pending(&self) -> bool {
    !self.cell_li.is_empty() || !self.cursor_li.is_empty()
  }

  pub fn reset(&mut self) {
    self.cell_li.clear();
    self.cursor_li.clear();
    self.esc_pending = false;
    self.csi_pending = false;
    self.csi_has_param = false;
    self.utf8.reset();
    self.prediction_epoch = self.confirmed_epoch.saturating_add(1);
  }

  fn current_cursor_state(&self, base: &Screen) -> (u16, u16, bool) {
    self.cursor_li.back().map_or(
      (base.cursor.row, base.cursor.col, base.cursor.wrap_pending),
      |c| (c.row, c.col, c.wrap_pending),
    )
  }

  fn current_cursor(&self, base: &Screen) -> (u16, u16) {
    let (row, col, _) = self.current_cursor_state(base);
    (row, col)
  }

  /// Queues a cell prediction, replacing any queued prediction for the same column.
  ///
  /// Line editing (insert/backspace shifts and overwrites) re-describes a column that an earlier
  /// keystroke already predicted. The older entry no longer matches the screen, so keeping it
  /// would make `cull` see a stale mismatch and kill an epoch that is still valid.
  fn push_cell(&mut self, pred: PredictedCell) {
    self.supersede(pred.row, pred.col, pred.col.saturating_add(1));
    self.push_cell_raw(pred);
  }

  /// Drops queued cell predictions for columns `[lo, hi)` of `row`.
  fn supersede(&mut self, row: u16, lo: u16, hi: u16) {
    if lo < hi {
      self
        .cell_li
        .retain(|p| p.row != row || p.col < lo || p.col >= hi);
    }
  }

  fn push_cell_raw(&mut self, pred: PredictedCell) {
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
    let base_epoch = self.prediction_epoch.max(self.confirmed_epoch);
    self.prediction_epoch = base_epoch.saturating_add(2);
  }

  /// Whether the overlay may be painted onto `screen` at all.
  fn can_overlay_pred(&self, screen: &Screen) -> bool {
    self.is_active()
      && (self.last_width == 0
        || (screen.cols == self.last_width && screen.rows == self.last_height))
      && (self.mode == PredictMode::Experimental || echo_visible(screen))
  }

  /// Returns whether applying predictions or status banner would mutate `base`.
  #[must_use]
  pub fn has_overlay(&self, base: &Screen, banner_opt: Option<&StatusBanner>) -> bool {
    banner_opt.is_some() || (self.can_overlay_pred(base) && self.has_pending())
  }
}
