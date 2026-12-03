use std::time::Instant;

use super::{
  GLITCH_FLAG_THRESHOLD, GLITCH_REPAIR_CNT, GLITCH_REPAIR_DOUBLE, GLITCH_REPAIR_MIN_INTERVAL,
  GLITCH_THRESHOLD, PredictMode, PredictedCell, PredictedCursor, PredictionEngine, echo_visible,
  state::RENDITION_MASK,
};
use crate::grid::Screen;

impl PredictionEngine {
  /// Reconciles pending predictions against the newly confirmed host screen and `echo_ack`.
  ///
  /// A mismatch on a *tentative* epoch only kills that epoch and the later predictions that build
  /// on it; cells confirmed by earlier epochs stay on screen. Only a mismatch on already-confirmed
  /// content, or a wrong cursor position, drops the whole overlay (Mosh's `kill_epoch` semantics).
  pub fn cull(&mut self, base: &Screen, echo_ack: u64, now: Instant) {
    if self.mode != PredictMode::Experimental && !echo_visible(base) {
      self.reset();
      return;
    }
    if base.rows != self.last_height || base.cols != self.last_width {
      self.last_height = base.rows;
      self.last_width = base.cols;
      self.reset();
      return;
    }
    if !self.has_pending() {
      return;
    }

    let mut max_confirmed = self.confirmed_epoch;
    let mut bad_epoch: Option<u64> = None;
    let mut full_reset = false;

    while self
      .cell_li
      .front()
      .is_some_and(|p| echo_ack >= p.expire_seq)
    {
      let Some(pred) = self.cell_li.pop_front() else {
        break;
      };
      let matched = self.cell_matched(base, &pred);
      if matched {
        // Only a cell whose content really changed proves the host applied the edit. A predicted
        // blank matches an already-blank cell, which is exactly what a password prompt looks like:
        // crediting it would confirm the epoch and start echoing the secret in clear text.
        if !pred.blank && pred.ch != pred.orig_ch {
          max_confirmed = max_confirmed.max(pred.epoch);
          self.repair_glitch(now, pred.created_at);
          self.propagate_rendition(base, &pred);
        }
        continue;
      }
      if pred.epoch > self.confirmed_epoch {
        bad_epoch = Some(pred.epoch);
      } else {
        full_reset = true;
      }
      break;
    }

    let mut confirmed_cursor: Option<(u16, u16)> = None;
    while self
      .cursor_li
      .front()
      .is_some_and(|c| echo_ack >= c.expire_seq)
    {
      let Some(cur) = self.cursor_li.pop_front() else {
        break;
      };
      confirmed_cursor = Some((cur.row, cur.col));
    }
    let cursor_bad =
      confirmed_cursor.is_some_and(|(row, col)| row != base.cursor.row || col != base.cursor.col);

    let pending_glitch = self.pending_glitch(now);
    if pending_glitch > self.glitch_trigger {
      self.glitch_trigger = pending_glitch;
    }
    if self.glitch_trigger > GLITCH_REPAIR_CNT {
      self.flagging = true;
    }

    if full_reset || cursor_bad {
      self.reset();
      self.prediction_epoch = self.confirmed_epoch.saturating_add(2);
      return;
    }

    self.confirmed_epoch = self.confirmed_epoch.max(max_confirmed);
    if let Some(bad) = bad_epoch {
      self.kill_epoch(bad, base, now);
    }
  }

  fn cell_matched(&self, base: &Screen, pred: &PredictedCell) -> bool {
    if pred.row >= base.rows || pred.col >= base.cols {
      return false;
    }
    let row = base.row(usize::from(pred.row));
    let col = usize::from(pred.col);
    let actual = row.cell_li[col];
    if pred.blank {
      actual.ch == ' '
        && (pred.width < 2 || row.cell_li.get(col + 1).is_some_and(|next| next.ch == ' '))
    } else if pred.width == 2 {
      actual.ch == pred.ch
        && row
          .cell_li
          .get(col + 1)
          .is_some_and(|next| next.is_wide_cont())
    } else {
      actual.ch == pred.ch
    }
  }

  /// A prompt confirmed quickly is evidence the link is healthy: retire one glitch credit.
  fn repair_glitch(&mut self, now: Instant, created_at: Instant) {
    if self.glitch_trigger == 0
      || now.saturating_duration_since(created_at) >= GLITCH_THRESHOLD
      || self
        .last_quick_confirm
        .is_some_and(|t| now.saturating_duration_since(t) < GLITCH_REPAIR_MIN_INTERVAL)
    {
      return;
    }
    self.last_quick_confirm = Some(now);
    self.glitch_trigger = self.glitch_trigger.saturating_sub(1);
  }

  /// Host confirmed this cell's content: adopt its rendition for every later prediction on the
  /// row. Typing into a prompt then keeps the same SGR even if the left-cell heuristic guessed
  /// wrong before the first echo landed.
  fn propagate_rendition(&mut self, base: &Screen, pred: &PredictedCell) {
    let cell = base.row(usize::from(pred.row)).cell_li[usize::from(pred.col)];
    let style_id = cell.style_id;
    let attr_bits = cell.attr & !RENDITION_MASK;
    for later in self
      .cell_li
      .iter_mut()
      .filter(|p| p.row == pred.row && p.col > pred.col)
    {
      later.style_id = style_id;
      later.attr = attr_bits;
    }
  }

  /// Highest glitch level implied by predictions that have been waiting too long unconfirmed.
  fn pending_glitch(&self, now: Instant) -> u32 {
    let cell_age = |p: &PredictedCell| now.saturating_duration_since(p.created_at);
    let cursor_age = |c: &PredictedCursor| now.saturating_duration_since(c.created_at);
    let mut level = 0;
    for age in self
      .cell_li
      .iter()
      .map(cell_age)
      .chain(self.cursor_li.iter().map(cursor_age))
    {
      if age >= GLITCH_FLAG_THRESHOLD {
        return GLITCH_REPAIR_DOUBLE;
      }
      if age >= GLITCH_THRESHOLD {
        level = GLITCH_REPAIR_CNT;
      }
    }
    level
  }

  /// Drops the predictions built on `bad_epoch` and re-anchors the cursor at the confirmed host
  /// position, so later keystrokes predict from where the application really is.
  fn kill_epoch(&mut self, bad_epoch: u64, base: &Screen, now: Instant) {
    self.cell_li.retain(|p| p.epoch < bad_epoch);
    self.cursor_li.retain(|c| c.epoch < bad_epoch);
    self.push_cursor(PredictedCursor {
      row: base.cursor.row,
      col: base.cursor.col,
      wrap_pending: false,
      expire_seq: 0,
      epoch: self.prediction_epoch,
      created_at: now,
    });
    self.prediction_epoch = self.prediction_epoch.max(bad_epoch).saturating_add(1);
  }
}
