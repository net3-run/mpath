use std::rc::Rc;

use super::{RowBuf, Screen};
use crate::cell::shared_blank_row;

impl Screen {
  /// Erases cells inside the current row over `start..end`.
  pub fn erase_row_range(&mut self, row_idx: u16, start: u16, end: u16) {
    let cols = self.cols;
    let start = usize::from(start);
    let end = usize::from(end).min(usize::from(cols));
    if row_idx >= self.rows || start >= end {
      return;
    }
    let blank = self.erase_cell();
    let rev = self.next_gen();
    let r = usize::from(row_idx);
    if blank.is_blank() && start >= usize::from(self.row(r).occ) && !self.row(r).wrapped {
      return;
    }
    if blank.is_blank() && start == 0 && end >= usize::from(cols) {
      self.active_buf_mut().set_rc(r, shared_blank_row(cols));
      return;
    }
    let row = self.row_mut(r);
    row.cell_li[start..end].fill(blank);
    row.clear_gr_range(start, end);
    row.repair_wide_pair(blank);
    if blank.is_blank() {
      if end + 1 >= usize::from(row.occ) {
        row.trim_occ();
      }
    } else {
      row.occ = row.occ.max(end as u16);
    }
    row.mark_dirty(rev);
  }

  /// ED (`CSI n J`): `0` = cursor to end, `1` = start to cursor, `2`/`3` = whole display.
  pub fn erase_display(&mut self, mode: u16) {
    let cols = self.cols;
    let rows = usize::from(self.rows);
    let c_row = self.cursor.row;
    let c_col = self.cursor.col;
    let blank = self.erase_cell();
    match mode {
      0 => {
        self.erase_row_range(c_row, c_col, cols);
        let rev = self.next_gen();
        let template = RowBuf::fill_row_rc(cols, blank, rev);
        let buf = self.active_buf_mut();
        for r in usize::from(c_row + 1)..rows {
          buf.set_rc(r, Rc::clone(&template));
        }
      }
      1 => {
        let rev = self.next_gen();
        let template = RowBuf::fill_row_rc(cols, blank, rev);
        {
          let buf = self.active_buf_mut();
          for r in 0..usize::from(c_row) {
            buf.set_rc(r, Rc::clone(&template));
          }
        }
        self.erase_row_range(c_row, 0, c_col + 1);
      }
      2 | 3 => {
        let rev = self.next_gen();
        self.active_buf_mut().reset_all(cols, blank, rev);
      }
      _ => {}
    }
  }

  /// EL (`CSI n K`): `0` = cursor to EOL, `1` = BOL to cursor, `2` = whole row.
  pub fn erase_line(&mut self, mode: u16) {
    let cols = self.cols;
    let r = self.cursor.row;
    let c = self.cursor.col;
    match mode {
      0 => self.erase_row_range(r, c, cols),
      1 => self.erase_row_range(r, 0, c + 1),
      2 => {
        let blank = self.erase_cell();
        let rev = self.next_gen();
        let row = RowBuf::fill_row_rc(cols, blank, rev);
        self.active_buf_mut().set_rc(usize::from(r), row);
      }
      _ => {}
    }
  }

  /// DCH (`CSI n P`): deletes `cnt` characters at cursor, shifting remaining left.
  pub fn delete_char_run(&mut self, cnt: u16) {
    let cols = usize::from(self.cols);
    let col = usize::from(self.cursor.col);
    let cnt = usize::from(cnt.max(1)).min(cols.saturating_sub(col));
    if cnt == 0 {
      return;
    }
    let blank = self.erase_cell();
    let rev = self.next_gen();
    let row_idx = usize::from(self.cursor.row);
    let row = self.row_mut(row_idx);
    if let Some(extra) = row.extra.as_mut() {
      extra.shift_left(col as u16, cnt as u16);
    }
    row.cell_li.copy_within(col + cnt..cols, col);
    row.cell_li[cols - cnt..cols].fill(blank);
    row.clear_gr_range(cols - cnt, cols);
    row.occ = cols as u16;
    // Extend `occ` before repairing: shifting can move a wide head's continuation past the row
    // edge, and the repair scan only covers `occ`.
    row.repair_wide_pair(blank);
    row.trim_occ();
    row.mark_dirty(rev);
  }

  /// ICH (`CSI n @`): inserts `cnt` blanks at cursor, shifting remaining right.
  pub fn insert_char_run(&mut self, cnt: u16) {
    let cols = usize::from(self.cols);
    let col = usize::from(self.cursor.col);
    let cnt = usize::from(cnt.max(1)).min(cols.saturating_sub(col));
    if cnt == 0 {
      return;
    }
    let blank = self.erase_cell();
    let rev = self.next_gen();
    let row_idx = usize::from(self.cursor.row);
    let row = self.row_mut(row_idx);
    if let Some(extra) = row.extra.as_mut() {
      extra.shift_right(col as u16, cnt as u16, cols as u16);
    }
    row.cell_li.copy_within(col..cols - cnt, col + cnt);
    row.cell_li[col..col + cnt].fill(blank);
    row.clear_gr_range(col, col + cnt);
    row.occ = cols as u16;
    row.repair_wide_pair(blank);
    row.trim_occ();
    row.mark_dirty(rev);
  }

  /// ECH (`CSI n X`): erases `cnt` characters starting at cursor without moving cursor.
  pub fn erase_char_run(&mut self, cnt: u16) {
    let end = self.cursor.col.saturating_add(cnt.max(1)).min(self.cols);
    self.erase_row_range(self.cursor.row, self.cursor.col, end);
  }
}
