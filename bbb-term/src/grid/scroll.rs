use super::Screen;

impl Screen {
  /// Scrolls `[top..=bottom]` up by `cnt` lines, inserting blank rows at the bottom.
  pub fn scroll_up_range(&mut self, top: u16, bottom: u16, cnt: u16) {
    let top = top.min(self.rows - 1);
    let bottom = bottom.min(self.rows - 1);
    if top > bottom || cnt == 0 {
      return;
    }
    let span = usize::from(bottom - top + 1);
    let shift = usize::from(cnt).min(span);
    let rev = self.next_gen();
    let blank = self.erase_cell();
    let cols = self.cols;
    self.active_buf_mut().scroll_up(
      usize::from(top),
      usize::from(bottom),
      shift,
      cols,
      blank,
      rev,
    );
  }

  /// Scrolls `[top..=bottom]` down by `cnt` lines, inserting blank rows at the top.
  pub fn scroll_down_range(&mut self, top: u16, bottom: u16, cnt: u16) {
    let top = top.min(self.rows - 1);
    let bottom = bottom.min(self.rows - 1);
    if top > bottom || cnt == 0 {
      return;
    }
    let span = usize::from(bottom - top + 1);
    let shift = usize::from(cnt).min(span);
    let rev = self.next_gen();
    let blank = self.erase_cell();
    let cols = self.cols;
    self.active_buf_mut().scroll_down(
      usize::from(top),
      usize::from(bottom),
      shift,
      cols,
      blank,
      rev,
    );
  }

  pub fn linefeed(&mut self) {
    self.cursor.wrap_pending = false;
    if self.cursor.row == self.scroll_bottom {
      self.scroll_up_range(self.scroll_top, self.scroll_bottom, 1);
    } else if self.cursor.row + 1 < self.rows {
      self.cursor.row += 1;
    }
  }

  pub fn reverse_index(&mut self) {
    self.cursor.wrap_pending = false;
    if self.cursor.row == self.scroll_top {
      self.scroll_down_range(self.scroll_top, self.scroll_bottom, 1);
    } else if self.cursor.row > 0 {
      self.cursor.row -= 1;
    }
  }
}
