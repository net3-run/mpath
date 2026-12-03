use std::time::Instant;

use super::{
  PredictMode, PredictedCell, PredictedCursor, PredictionEngine, echo_visible,
  state::{EffCell, RENDITION_MASK},
};
use crate::{
  bufencode::Utf8Step,
  grid::{Screen, width_bucket},
  style::{STYLE_DEFAULT, Style},
};

/// Two consecutive empty cells mark the gutter before a right prompt or status field. Shifting
/// stops there so a mid-line insert never drags the right-hand prompt along with the line.
const RIGHT_PROMPT_GAP: u32 = 2;

impl PredictionEngine {
  /// Processes newly typed local bytes against `base` screen and `user_seq`.
  pub fn on_user_bytes(&mut self, byte_li: &[u8], base: &Screen, user_seq: u64, now: Instant) {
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

    for &b in byte_li {
      if self.utf8.is_pending() {
        match self.utf8.push_cont(b) {
          Utf8Step::Pending => continue,
          Utf8Step::Complete(ch_opt) => {
            if let Some(ch) = ch_opt {
              self.predict_char(ch, base, user_seq, now);
            }
            continue;
          }
          Utf8Step::InvalidLead => {}
        }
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
              wrap_pending: false,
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
              wrap_pending: false,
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
            wrap_pending: false,
            expire_seq: user_seq,
            epoch: self.prediction_epoch,
            created_at: now,
          });
        }
        0x7F | 0x08 => self.predict_backspace(base, user_seq, now),
        0x20..=0x7E => self.predict_char(char::from(b), base, user_seq, now),
        0xC0..=0xF7 => {
          if !self.utf8.start(b) {
            self.become_tentative();
          }
        }
        _ => self.become_tentative(),
      }
    }
  }

  /// Effective content of `(row, col)`: the newest queued prediction if any, else the host cell.
  fn effective_at(&self, base: &Screen, row: u16, col: usize) -> EffCell {
    if let Some(p) = self
      .cell_li
      .iter()
      .rev()
      .find(|p| p.row == row && usize::from(p.col) == col)
    {
      return EffCell {
        ch: if p.blank { ' ' } else { p.ch },
        width: if p.blank { 1 } else { p.width },
        style_id: p.style_id,
        attr: p.attr,
        has_gr: false,
      };
    }
    if row < base.rows && col < usize::from(base.cols) {
      let cell = base.row(usize::from(row)).cell_li[col];
      return EffCell {
        ch: cell.ch,
        width: cell.width(),
        style_id: cell.style_id,
        attr: cell.attr & !RENDITION_MASK,
        has_gr: cell.has_grapheme(),
      };
    }
    EffCell::BLANK
  }

  /// End (exclusive) of the editable run starting at `col`, or `None` when it cannot be shifted.
  ///
  /// A run is shiftable only while every cell is a plain single-column glyph: wide heads and their
  /// continuation cells cannot be moved half-way, and a grapheme cluster would lose its combining
  /// scalars. A two-cell blank gutter ends the run so right-aligned prompts stay put.
  fn shiftable_tail_end(&self, base: &Screen, row: u16, start: usize) -> Option<usize> {
    if row >= base.rows || start >= usize::from(base.cols) {
      return None;
    }
    let mut end = start;
    let mut gap = 0u32;
    for col in start..usize::from(base.cols) {
      let eff = self.effective_at(base, row, col);
      if eff.width != 1 || eff.has_gr {
        return None;
      }
      if eff.ch == ' ' {
        gap += 1;
        if gap >= RIGHT_PROMPT_GAP {
          break;
        }
      } else {
        gap = 0;
        end = col + 1;
      }
    }
    (end > start && end < usize::from(base.cols)).then_some(end)
  }

  /// Style and attribute bits a newly typed scalar inherits from the cell to its left.
  fn left_rendition(&self, base: &Screen, row: u16, col: usize) -> (u16, u16) {
    if col == 0 {
      let style = Style {
        fg: base.cursor.fg,
        bg: base.cursor.bg,
        ul: base.cursor.ul,
      };
      return (
        base.style_tab.find(style).unwrap_or(STYLE_DEFAULT),
        base.cursor.attr & !RENDITION_MASK,
      );
    }
    let eff = self.effective_at(base, row, col - 1);
    (eff.style_id, eff.attr & !RENDITION_MASK)
  }

  fn base_char_at(base: &Screen, row: u16, col: u16) -> char {
    if row < base.rows && col < base.cols {
      base.row(usize::from(row)).cell_li[usize::from(col)].ch
    } else {
      ' '
    }
  }

  fn base_rendition(base: &Screen, row: u16, col: u16) -> (u16, u16) {
    if row < base.rows && col < base.cols {
      let cell = base.row(usize::from(row)).cell_li[usize::from(col)];
      (cell.style_id, cell.attr & !RENDITION_MASK)
    } else {
      (STYLE_DEFAULT, 0)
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

  /// Shifts `[start, end)` one column right to open a slot at `start`.
  #[expect(
    clippy::too_many_arguments,
    reason = "prediction edits share a flat argument set with the surrounding helpers"
  )]
  fn shift_right(
    &mut self,
    base: &Screen,
    row: u16,
    start: usize,
    end: usize,
    user_seq: u64,
    now: Instant,
  ) {
    let src: Vec<EffCell> = (start..end)
      .map(|col| self.effective_at(base, row, col))
      .collect();
    self.supersede(row, (start + 1) as u16, (end + 1) as u16);
    // Right-to-left so a destination never overwrites a source that is still to be moved.
    for (off, cell) in src.iter().enumerate().rev() {
      let dst = (start + off + 1) as u16;
      self.push_cell_raw(PredictedCell {
        row,
        col: dst,
        ch: cell.ch,
        orig_ch: Self::base_char_at(base, row, dst),
        width: 1,
        style_id: cell.style_id,
        attr: cell.attr,
        expire_seq: user_seq,
        epoch: self.prediction_epoch,
        created_at: now,
        blank: cell.ch == ' ',
      });
    }
  }

  /// Shifts `[start + 1, end)` one column left and blanks the vacated last column.
  #[expect(
    clippy::too_many_arguments,
    reason = "prediction edits share a flat argument set with the surrounding helpers"
  )]
  fn shift_left(
    &mut self,
    base: &Screen,
    row: u16,
    start: usize,
    end: usize,
    user_seq: u64,
    now: Instant,
  ) {
    let src: Vec<EffCell> = (start..end)
      .map(|col| self.effective_at(base, row, col))
      .collect();
    self.supersede(row, start as u16, end as u16);
    for (off, _) in src.iter().enumerate() {
      let col = start + off;
      let (ch, style_id, attr, blank) = match src.get(off + 1) {
        Some(next) => (next.ch, next.style_id, next.attr, next.ch == ' '),
        // The deleted run shrinks by one: erase its former last column in place.
        None => self.erase_rendition(base, row, col),
      };
      self.push_cell_raw(PredictedCell {
        row,
        col: col as u16,
        ch,
        orig_ch: Self::base_char_at(base, row, col as u16),
        width: 1,
        style_id,
        attr,
        expire_seq: user_seq,
        epoch: self.prediction_epoch,
        created_at: now,
        blank,
      });
    }
  }

  fn erase_rendition(&self, base: &Screen, row: u16, col: usize) -> (char, u16, u16, bool) {
    let (style_id, attr) = Self::base_rendition(base, row, col as u16);
    (' ', style_id, attr, true)
  }

  /// Predicts one inserted scalar, shifting the tail of the line when typing mid-line.
  fn predict_char(&mut self, ch: char, base: &Screen, user_seq: u64, now: Instant) {
    let w = width_bucket(ch);
    if w == 0 {
      return;
    }
    let width = if w >= 2 { 2u8 } else { 1u8 };
    if usize::from(width) > usize::from(base.cols) {
      self.become_tentative();
      return;
    }
    let (mut r, mut c, wrap_pending) = self.current_cursor_state(base);
    if wrap_pending || usize::from(c) + usize::from(width) > usize::from(base.cols) {
      if r + 1 < base.rows {
        r += 1;
        c = 0;
      } else {
        self.become_tentative();
        return;
      }
    }

    let (style_id, attr) = self.left_rendition(base, r, usize::from(c));
    // Insert before existing text: move the non-blank tail right by one column. Only plain
    // one-column glyphs qualify; anything else falls back to an overwrite below.
    if width == 1
      && let Some(end) = self.shiftable_tail_end(base, r, usize::from(c))
    {
      self.shift_right(base, r, usize::from(c), end, user_seq, now);
    }

    let orig_ch = Self::base_char_at(base, r, c);
    self.push_cell(PredictedCell {
      row: r,
      col: c,
      ch,
      orig_ch,
      width,
      style_id,
      attr,
      expire_seq: user_seq,
      epoch: self.prediction_epoch,
      created_at: now,
      blank: false,
    });
    let end_col = usize::from(c) + usize::from(width);
    let (next_c, wrap_after) = if end_col >= usize::from(base.cols) {
      (base.cols - 1, true)
    } else {
      (end_col as u16, false)
    };
    self.push_cursor(PredictedCursor {
      row: r,
      col: next_c,
      wrap_pending: wrap_after,
      expire_seq: user_seq,
      epoch: self.prediction_epoch,
      created_at: now,
    });
  }

  /// Predicts one backspace, shifting the rest of the line left when the tail is plain text.
  fn predict_backspace(&mut self, base: &Screen, user_seq: u64, now: Instant) {
    let (r, c) = self.current_cursor(base);
    if c == 0 {
      return;
    }
    let bw = self.backspace_width(base, r, c);
    let target = c - u16::from(bw);
    let start = usize::from(target);
    if bw == 1
      && let Some(end) = self.shiftable_tail_end(base, r, start)
    {
      self.shift_left(base, r, start, end, user_seq, now);
    } else {
      let orig_ch = Self::base_char_at(base, r, target);
      let (style_id, attr) = Self::base_rendition(base, r, target);
      self.push_cell(PredictedCell {
        row: r,
        col: target,
        ch: ' ',
        orig_ch,
        width: bw,
        style_id,
        attr,
        expire_seq: user_seq,
        epoch: self.prediction_epoch,
        created_at: now,
        blank: true,
      });
    }
    self.push_cursor(PredictedCursor {
      row: r,
      col: target,
      wrap_pending: false,
      expire_seq: user_seq,
      epoch: self.prediction_epoch,
      created_at: now,
    });
  }
}
