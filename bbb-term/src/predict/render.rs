use std::time::Instant;

use super::{
  BANNER_BG, BANNER_FG, GLITCH_FLAG_THRESHOLD, PredictionEngine, StatusBanner,
  state::RENDITION_MASK,
};
use crate::{
  cell::{Cell, Color, attr},
  grid::{Screen, term_mode, width_bucket},
};

impl PredictionEngine {
  /// Renders active confirmed-epoch predictions and optional network status bar onto `view`.
  pub fn apply_overlay(&self, view: &mut Screen, banner_opt: Option<&StatusBanner>, now: Instant) {
    if self.can_overlay_pred(view) {
      let cols = view.cols;
      let row_cnt = view.rows;
      let confirmed_epoch = self.confirmed_epoch;
      let rev = if self.cell_li.is_empty() {
        0
      } else {
        view.next_gen()
      };
      let mut dirty_row_li: Vec<u16> = Vec::new();
      for pred in &self.cell_li {
        if pred.epoch > confirmed_epoch.saturating_add(1) {
          continue;
        }
        if pred.row >= row_cnt || pred.col >= cols {
          continue;
        }
        let underline =
          self.flagging || now.saturating_duration_since(pred.created_at) >= GLITCH_FLAG_THRESHOLD;
        let mut new_attr = pred.attr & !RENDITION_MASK;
        if underline && !pred.blank {
          new_attr |= attr::UNDERLINE;
        }
        let row = view.row_mut(usize::from(pred.row));
        let c = usize::from(pred.col);
        let style_id = pred.style_id;
        if pred.blank {
          row.set_cell(c, Cell::blank_with(style_id, new_attr));
          if pred.width == 2 && c + 1 < usize::from(cols) {
            row.set_cell(c + 1, Cell::blank_with(style_id, new_attr));
          }
        } else if pred.width == 2 && c + 1 < usize::from(cols) {
          row.set_wide_pair(
            c,
            Cell::wide(pred.ch, style_id, new_attr),
            Cell::wide_cont(style_id, new_attr),
          );
        } else {
          row.set_cell(c, Cell::new(pred.ch, style_id, new_attr));
        }
        if !dirty_row_li.contains(&pred.row) {
          dirty_row_li.push(pred.row);
        }
      }
      for r in dirty_row_li {
        let row = view.row_mut(usize::from(r));
        row.repair_wide_pair(Cell::BLANK);
        row.trim_occ();
        row.mark_dirty(rev);
      }
      if let Some(cur) = self
        .cursor_li
        .iter()
        .rev()
        .find(|c| c.epoch <= confirmed_epoch.saturating_add(1))
        && cur.row < row_cnt
        && cur.col < cols
      {
        view.cursor.row = cur.row;
        view.cursor.col = cur.col;
        view.cursor.wrap_pending = false;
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
      let sid = view.style_tab.intern_fg_bg(fg, bg);
      let row = view.row_mut(0);
      row.reset(Cell::blank_with(sid, bar_attr), rev);
      let mut col = 0usize;
      for ch in banner.text.chars() {
        let w = usize::from(width_bucket(ch));
        if w == 0 {
          continue;
        }
        if col + w > cols {
          break;
        }
        if w == 2 && col + 1 < cols {
          row.set_cell(col, Cell::wide(ch, sid, bar_attr));
          row.set_cell(col + 1, Cell::wide_cont(sid, bar_attr));
        } else {
          row.set_cell(col, Cell::new(ch, sid, bar_attr));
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
