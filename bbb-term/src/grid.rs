use std::collections::VecDeque;

use unicode_width::UnicodeWidthChar;

use crate::cell::{Cell, Row, attr};

const MAX_KBD_STACK: usize = 16;
pub(crate) const MAX_OSC_QUEUE: usize = 16;

/// Terminal mode bitflags synchronized across host and client.
pub mod term_mode {
  pub const AUTOWRAP: u16 = 1 << 0;
  pub const ORIGIN: u16 = 1 << 1;
  pub const CURSOR_VISIBLE: u16 = 1 << 2;
  pub const ALT_SCREEN: u16 = 1 << 3;
  pub const APP_CURSOR: u16 = 1 << 4;
  pub const APP_KEYPAD: u16 = 1 << 5;
  pub const BRACKETED_PASTE: u16 = 1 << 6;
  pub const FOCUS_EVENT: u16 = 1 << 7;
  pub const SGR_MOUSE: u16 = 1 << 8;
  pub const SYNC_OUTPUT: u16 = 1 << 9;
  pub const DEFAULT_FLAGS: u16 = AUTOWRAP | CURSOR_VISIBLE;
}

/// Active cursor coordinates and current SGR rendition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Cursor {
  pub col: u16,
  pub row: u16,
  pub fg: u32,
  pub bg: u32,
  pub attr: u16,
  pub wrap_pending: bool,
}

/// Complete deterministic terminal screen buffer (primary + alternate screens).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screen {
  pub cols: u16,
  pub rows: u16,
  pub primary_li: Vec<Row>,
  pub alt_li: Vec<Row>,
  pub cursor: Cursor,
  pub cursor_style: u8,
  pub saved_primary: Cursor,
  pub saved_alt: Cursor,
  pub scroll_top: u16,
  pub scroll_bottom: u16,
  pub mode: u16,
  pub mouse_mode: u16,
  pub kbd_primary_li: Vec<u16>,
  pub kbd_alt_li: Vec<u16>,
  pub modify_other_keys: u8,
  pub title: String,
  pub title_rev: u64,
  pub osc_seq: u64,
  pub osc_li: VecDeque<(u64, Vec<u8>)>,
  pub bell_cnt: u32,
  pub last_ch: char,
  pub gen_ctr: u64,
}

impl Screen {
  /// Creates a clean `cols x rows` terminal screen.
  #[must_use]
  pub fn new(cols: u16, rows: u16) -> Self {
    let cols = cols.max(1);
    let rows = rows.max(1);
    let primary_li = (0..rows).map(|_| Row::blank(cols, 1)).collect();
    let alt_li = (0..rows).map(|_| Row::blank(cols, 1)).collect();
    Self {
      cols,
      rows,
      primary_li,
      alt_li,
      cursor: Cursor::default(),
      cursor_style: 0,
      saved_primary: Cursor::default(),
      saved_alt: Cursor::default(),
      scroll_top: 0,
      scroll_bottom: rows - 1,
      mode: term_mode::DEFAULT_FLAGS,
      mouse_mode: 0,
      kbd_primary_li: Vec::new(),
      kbd_alt_li: Vec::new(),
      modify_other_keys: 0,
      title: String::new(),
      title_rev: 0,
      osc_seq: 0,
      osc_li: VecDeque::new(),
      bell_cnt: 0,
      last_ch: ' ',
      gen_ctr: 1,
    }
  }

  fn active_kbd_li(&self) -> &[u16] {
    if self.is_alt_screen() {
      &self.kbd_alt_li
    } else {
      &self.kbd_primary_li
    }
  }

  fn active_kbd_li_mut(&mut self) -> &mut Vec<u16> {
    if self.is_alt_screen() {
      &mut self.kbd_alt_li
    } else {
      &mut self.kbd_primary_li
    }
  }

  /// Active Kitty keyboard protocol enhancement flags for the current screen.
  #[must_use]
  #[inline]
  pub fn kbd_flags(&self) -> u16 {
    self.active_kbd_li().last().copied().unwrap_or(0)
  }

  /// Replaces the active Kitty keyboard flags (used by diff application).
  pub fn set_kbd_flags(&mut self, flags: u16) {
    let stack = self.active_kbd_li_mut();
    if stack.is_empty() {
      if flags != 0 {
        stack.push(flags);
      }
    } else if let Some(top) = stack.last_mut() {
      *top = flags;
    }
  }

  /// Pushes Kitty keyboard flags (`CSI > flags u`) onto the active screen stack.
  pub fn push_kbd_flags(&mut self, flags: u16) {
    let stack = self.active_kbd_li_mut();
    if stack.len() >= MAX_KBD_STACK {
      stack.remove(0);
    }
    stack.push(flags);
  }

  /// Pops `cnt` entries from the active Kitty keyboard stack (`CSI < cnt u`).
  pub fn pop_kbd_flags(&mut self, cnt: u16) {
    let stack = self.active_kbd_li_mut();
    let keep = stack.len().saturating_sub(usize::from(cnt.max(1)));
    stack.truncate(keep);
  }

  /// Updates Kitty keyboard flags (`CSI = flags ; mode u`).
  pub fn update_kbd_flags(&mut self, flags: u16, mode: u16) {
    let stack = self.active_kbd_li_mut();
    let cur = stack.last().copied().unwrap_or(0);
    let next = match mode {
      1 => flags,
      2 => cur | flags,
      3 => cur & !flags,
      _ => return,
    };
    if stack.is_empty() {
      if next != 0 {
        stack.push(next);
      }
    } else if let Some(top) = stack.last_mut() {
      *top = next;
    }
  }

  /// Appends one bounded one-shot OSC payload to the passthrough queue.
  pub fn push_osc(&mut self, payload: Vec<u8>) {
    self.osc_seq = self.osc_seq.wrapping_add(1);
    self.osc_li.push_back((self.osc_seq, payload));
    while self.osc_li.len() > MAX_OSC_QUEUE {
      self.osc_li.pop_front();
    }
  }

  #[inline]
  pub(crate) fn next_gen(&mut self) -> u64 {
    self.gen_ctr = self.gen_ctr.wrapping_add(1);
    self.gen_ctr
  }

  #[must_use]
  #[inline]
  pub const fn is_alt_screen(&self) -> bool {
    (self.mode & term_mode::ALT_SCREEN) != 0
  }

  #[must_use]
  #[inline]
  pub const fn has_mode(&self, flag: u16) -> bool {
    (self.mode & flag) != 0
  }

  #[inline]
  pub fn set_mode(&mut self, flag: u16, on: bool) {
    if on {
      self.mode |= flag;
    } else {
      self.mode &= !flag;
    }
  }

  /// Active row slice (either primary or alternate screen).
  #[must_use]
  #[inline]
  pub fn active_row_li(&self) -> &[Row] {
    if self.is_alt_screen() {
      &self.alt_li
    } else {
      &self.primary_li
    }
  }

  #[inline]
  pub fn active_row_li_mut(&mut self) -> &mut Vec<Row> {
    if self.is_alt_screen() {
      &mut self.alt_li
    } else {
      &mut self.primary_li
    }
  }

  /// Writes a contiguous slice of printable ASCII bytes (`0x20..=0x7E`),
  /// preserving exact wide-cell boundary cleanup and autowrap semantics.
  pub fn put_ascii_run(&mut self, mut bytes: &[u8]) {
    if bytes.is_empty() {
      return;
    }
    let cols = usize::from(self.cols);
    let autowrap = self.has_mode(term_mode::AUTOWRAP);
    let fg = self.cursor.fg;
    let bg = self.cursor.bg;
    let cur_attr = self.cursor.attr & !attr::WIDE_CONT;

    while !bytes.is_empty() {
      if self.cursor.wrap_pending {
        if autowrap {
          let rev = self.next_gen();
          let row_idx = usize::from(self.cursor.row);
          let row = &mut self.active_row_li_mut()[row_idx];
          row.wrapped = true;
          row.rev = rev;
          self.cursor.col = 0;
          self.linefeed();
        } else {
          self.cursor.wrap_pending = false;
        }
      }

      let col = usize::from(self.cursor.col);
      let row_idx = usize::from(self.cursor.row);
      let avail = cols - col;
      let take = bytes.len().min(avail);
      let chunk = &bytes[..take];
      let end = col + take;

      let rev = self.next_gen();
      let row = &mut self.active_row_li_mut()[row_idx];
      if row.cell_li[col].is_wide_cont() && col > 0 {
        row.cell_li[col - 1] = Cell::BLANK;
      }
      if row.cell_li[end - 1].width == 2 && end < cols {
        row.cell_li[end] = Cell::BLANK;
      }
      for (dst, &b) in row.cell_li[col..end].iter_mut().zip(chunk) {
        *dst = Cell::new(char::from(b), fg, bg, cur_attr, 1);
      }
      row.rev = rev;
      self.last_ch = char::from(chunk[take - 1]);

      if end >= cols {
        self.cursor.col = (cols - 1) as u16;
        self.cursor.wrap_pending = autowrap;
        if !autowrap && bytes.len() > take {
          // Overwrite the rightmost column with remaining bytes without wrapping.
          let last = bytes[bytes.len() - 1];
          let rev_last = self.next_gen();
          let row_tail = &mut self.active_row_li_mut()[row_idx];
          row_tail.cell_li[cols - 1] = Cell::new(char::from(last), fg, bg, cur_attr, 1);
          row_tail.rev = rev_last;
          self.last_ch = char::from(last);
          break;
        }
      } else {
        self.cursor.col = end as u16;
      }
      bytes = &bytes[take..];
    }
  }

  /// Writes a valid UTF-8 text run while hoisting grid lookups and batching `row.rev` updates.
  pub fn put_utf8_run(&mut self, text: &str) {
    if text.is_empty() {
      return;
    }
    let cols = usize::from(self.cols);
    let autowrap = self.has_mode(term_mode::AUTOWRAP);
    let fg = self.cursor.fg;
    let bg = self.cursor.bg;
    let cur_attr = self.cursor.attr & !attr::WIDE_CONT;
    let mut rev = 0u64;
    let mut dirty_row: Option<usize> = None;

    for ch in text.chars() {
      let w = if ch.is_ascii() {
        u8::from(ch >= ' ' && ch != '\x7F')
      } else {
        let cw = ch.width().unwrap_or(0);
        if cw == 0 {
          0
        } else if cw >= 2 {
          2
        } else {
          1
        }
      };
      if w == 0 {
        continue;
      }
      self.last_ch = ch;
      if self.cursor.wrap_pending {
        if autowrap {
          let r = if dirty_row.is_some() {
            rev
          } else {
            self.next_gen()
          };
          dirty_row = None;
          let row_idx = usize::from(self.cursor.row);
          let row = &mut self.active_row_li_mut()[row_idx];
          row.wrapped = true;
          row.rev = r;
          self.cursor.col = 0;
          self.linefeed();
        } else {
          self.cursor.wrap_pending = false;
        }
      }
      if w == 2 && cols >= 2 && usize::from(self.cursor.col) + 1 >= cols {
        if autowrap {
          let r = if dirty_row.is_some() {
            rev
          } else {
            self.next_gen()
          };
          dirty_row = None;
          let row_idx = usize::from(self.cursor.row);
          let col_idx = usize::from(self.cursor.col);
          let row = &mut self.active_row_li_mut()[row_idx];
          row.cell_li[col_idx] = Cell::BLANK;
          row.wrapped = true;
          row.rev = r;
          self.cursor.col = 0;
          self.linefeed();
        } else {
          continue;
        }
      }

      let col = usize::from(self.cursor.col);
      let row_idx = usize::from(self.cursor.row);
      if dirty_row != Some(row_idx) {
        rev = self.next_gen();
        dirty_row = Some(row_idx);
      }
      let row = &mut self.active_row_li_mut()[row_idx];
      if row.cell_li[col].is_wide_cont() && col > 0 {
        row.cell_li[col - 1] = Cell::BLANK;
      } else if row.cell_li[col].width == 2 && col + 1 < cols {
        row.cell_li[col + 1] = Cell::BLANK;
      }

      if w == 2 && col + 1 < cols {
        if row.cell_li[col + 1].width == 2 && col + 2 < cols {
          row.cell_li[col + 2] = Cell::BLANK;
        }
        row.cell_li[col] = Cell::new(ch, fg, bg, cur_attr, 2);
        row.cell_li[col + 1] = Cell::new(' ', fg, bg, cur_attr | attr::WIDE_CONT, 0);
        row.rev = rev;
        if col + 2 >= cols {
          self.cursor.col = (cols - 1) as u16;
          self.cursor.wrap_pending = autowrap;
        } else {
          self.cursor.col = (col + 2) as u16;
        }
      } else {
        row.cell_li[col] = Cell::new(ch, fg, bg, cur_attr, 1);
        row.rev = rev;
        if col + 1 >= cols {
          self.cursor.wrap_pending = autowrap;
        } else {
          self.cursor.col = (col + 1) as u16;
        }
      }
    }
  }

  /// Current blank fill cell preserving active SGR background if non-default.
  #[must_use]
  #[inline]
  pub const fn erase_cell(&self) -> Cell {
    Cell::blank_with(0, self.cursor.bg, 0)
  }

  /// Resizes both primary and alternate buffers, clamping cursor and scroll margins.
  pub fn resize(&mut self, cols: u16, rows: u16) {
    let cols = cols.max(1);
    let rows = rows.max(1);
    if self.cols == cols && self.rows == rows {
      return;
    }
    let rev = self.next_gen();
    for buf in [&mut self.primary_li, &mut self.alt_li] {
      for row in buf.iter_mut() {
        row.resize(cols, rev);
      }
      if buf.len() < usize::from(rows) {
        buf.resize_with(usize::from(rows), || Row::blank(cols, rev));
      } else if buf.len() > usize::from(rows) {
        // Drop top lines first on shrink when cursor sits near bottom.
        let excess = buf.len() - usize::from(rows);
        let top_drop =
          excess.min(usize::from(self.cursor.row).saturating_sub(usize::from(rows - 1)));
        if top_drop > 0 {
          buf.drain(0..top_drop);
          self.cursor.row = self.cursor.row.saturating_sub(top_drop as u16);
        }
        buf.truncate(usize::from(rows));
      }
    }
    self.cols = cols;
    self.rows = rows;
    self.scroll_top = 0;
    self.scroll_bottom = rows - 1;
    self.cursor.col = self.cursor.col.min(cols - 1);
    self.cursor.row = self.cursor.row.min(rows - 1);
    self.cursor.wrap_pending = false;
  }

  /// Switches between primary and alternate screens.
  pub fn set_alt_screen(&mut self, enable: bool, clear_alt: bool) {
    if enable == self.is_alt_screen() {
      return;
    }
    let rev = self.next_gen();
    if enable {
      self.saved_primary = self.cursor;
      self.set_mode(term_mode::ALT_SCREEN, true);
      if clear_alt {
        for row in &mut self.alt_li {
          row.reset(Cell::BLANK, rev);
        }
      }
    } else {
      self.set_mode(term_mode::ALT_SCREEN, false);
      self.cursor = self.saved_primary;
      self.cursor.col = self.cursor.col.min(self.cols - 1);
      self.cursor.row = self.cursor.row.min(self.rows - 1);
      self.cursor.wrap_pending = false;
    }
    self.scroll_top = 0;
    self.scroll_bottom = self.rows - 1;
  }

  /// Resets terminal state (RIS `ESC c`).
  pub fn reset(&mut self) {
    let rev = self.next_gen();
    for row in &mut self.primary_li {
      row.reset(Cell::BLANK, rev);
    }
    for row in &mut self.alt_li {
      row.reset(Cell::BLANK, rev);
    }
    self.cursor = Cursor::default();
    self.cursor_style = 0;
    self.saved_primary = Cursor::default();
    self.saved_alt = Cursor::default();
    self.scroll_top = 0;
    self.scroll_bottom = self.rows - 1;
    self.mode = term_mode::DEFAULT_FLAGS;
    self.mouse_mode = 0;
    self.kbd_primary_li.clear();
    self.kbd_alt_li.clear();
    self.modify_other_keys = 0;
    self.last_ch = ' ';
  }

  /// Soft terminal reset (DECSTR `CSI ! p`) preserving cell contents.
  pub fn soft_reset(&mut self) {
    self.cursor.fg = 0;
    self.cursor.bg = 0;
    self.cursor.attr = 0;
    self.cursor.wrap_pending = false;
    self.cursor_style = 0;
    self.saved_primary = Cursor::default();
    self.saved_alt = Cursor::default();
    self.scroll_top = 0;
    self.scroll_bottom = self.rows - 1;
    self.mode = (self.mode & term_mode::ALT_SCREEN) | term_mode::DEFAULT_FLAGS;
    self.mouse_mode = 0;
    self.modify_other_keys = 0;
    self.active_kbd_li_mut().clear();
  }

  pub fn save_cursor(&mut self) {
    if self.is_alt_screen() {
      self.saved_alt = self.cursor;
    } else {
      self.saved_primary = self.cursor;
    }
  }

  pub fn restore_cursor(&mut self) {
    self.cursor = if self.is_alt_screen() {
      self.saved_alt
    } else {
      self.saved_primary
    };
    self.cursor.col = self.cursor.col.min(self.cols - 1);
    self.cursor.row = self.cursor.row.min(self.rows - 1);
    self.cursor.wrap_pending = false;
  }

  /// Moves cursor to 0-based `(col, row)` respecting origin mode if `respect_origin` is true.
  pub fn move_to(&mut self, col: u16, row: u16, respect_origin: bool) {
    self.cursor.wrap_pending = false;
    let target_col = col.min(self.cols - 1);
    let target_row = if respect_origin && self.has_mode(term_mode::ORIGIN) {
      row.saturating_add(self.scroll_top).min(self.scroll_bottom)
    } else {
      row.min(self.rows - 1)
    };
    self.cursor.col = target_col;
    self.cursor.row = target_row;
  }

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
    let rows = self.active_row_li_mut();
    let slice = &mut rows[usize::from(top)..=usize::from(bottom)];
    slice.rotate_left(shift);
    for row in &mut slice[span - shift..] {
      if row.cell_li.len() != usize::from(cols) {
        row.cell_li.resize(usize::from(cols), blank);
      }
      row.reset(blank, rev);
    }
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
    let rows = self.active_row_li_mut();
    let slice = &mut rows[usize::from(top)..=usize::from(bottom)];
    slice.rotate_right(shift);
    for row in &mut slice[..shift] {
      if row.cell_li.len() != usize::from(cols) {
        row.cell_li.resize(usize::from(cols), blank);
      }
      row.reset(blank, rev);
    }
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

  /// Writes one printable Unicode scalar at the cursor, handling autowrap and CJK wide glyphs.
  pub fn put_char(&mut self, ch: char) {
    let w = ch.width().unwrap_or(0);
    if w == 0 {
      return;
    }
    self.last_ch = ch;
    let width = if w >= 2 { 2u8 } else { 1u8 };
    if self.cursor.wrap_pending {
      if self.has_mode(term_mode::AUTOWRAP) {
        let rev = self.next_gen();
        let row_idx = usize::from(self.cursor.row);
        self.active_row_li_mut()[row_idx].wrapped = true;
        self.active_row_li_mut()[row_idx].rev = rev;
        self.cursor.col = 0;
        self.linefeed();
      } else {
        self.cursor.wrap_pending = false;
      }
    }
    if width == 2 && self.cols >= 2 && self.cursor.col + 1 >= self.cols {
      if self.has_mode(term_mode::AUTOWRAP) {
        let rev = self.next_gen();
        let row_idx = usize::from(self.cursor.row);
        let col_idx = usize::from(self.cursor.col);
        let row = &mut self.active_row_li_mut()[row_idx];
        row.cell_li[col_idx] = Cell::BLANK;
        row.wrapped = true;
        row.rev = rev;
        self.cursor.col = 0;
        self.linefeed();
      } else {
        return;
      }
    }

    let rev = self.next_gen();
    let col = usize::from(self.cursor.col);
    let row_idx = usize::from(self.cursor.row);
    let fg = self.cursor.fg;
    let bg = self.cursor.bg;
    let cur_attr = self.cursor.attr & !attr::WIDE_CONT;
    let cols = usize::from(self.cols);

    let row = &mut self.active_row_li_mut()[row_idx];
    // Clear the partner half if overwriting an existing wide cell.
    if row.cell_li[col].is_wide_cont() && col > 0 {
      row.cell_li[col - 1] = Cell::BLANK;
    } else if row.cell_li[col].width == 2 && col + 1 < cols {
      row.cell_li[col + 1] = Cell::BLANK;
    }

    if width == 2 && col + 1 < cols {
      if row.cell_li[col + 1].width == 2 && col + 2 < cols {
        row.cell_li[col + 2] = Cell::BLANK;
      }
      row.cell_li[col] = Cell::new(ch, fg, bg, cur_attr, 2);
      row.cell_li[col + 1] = Cell::new(' ', fg, bg, cur_attr | attr::WIDE_CONT, 0);
      row.rev = rev;
      if col + 2 >= cols {
        self.cursor.col = (cols - 1) as u16;
        self.cursor.wrap_pending = self.has_mode(term_mode::AUTOWRAP);
      } else {
        self.cursor.col = (col + 2) as u16;
      }
    } else {
      row.cell_li[col] = Cell::new(ch, fg, bg, cur_attr, 1);
      row.rev = rev;
      if col + 1 >= cols {
        self.cursor.wrap_pending = self.has_mode(term_mode::AUTOWRAP);
      } else {
        self.cursor.col = (col + 1) as u16;
      }
    }
  }

  /// Erases cells inside the current row over `start..end`.
  pub fn erase_row_range(&mut self, row_idx: u16, start: u16, end: u16) {
    if row_idx >= self.rows || start >= end {
      return;
    }
    let start = usize::from(start);
    let end = usize::from(end).min(usize::from(self.cols));
    let blank = self.erase_cell();
    let rev = self.next_gen();
    let row = &mut self.active_row_li_mut()[usize::from(row_idx)];
    if start < end {
      row.cell_li[start..end].fill(blank);
      row.rev = rev;
    }
  }

  /// ED (`CSI n J`): `0` = cursor to end, `1` = start to cursor, `2`/`3` = whole display.
  pub fn erase_display(&mut self, mode: u16) {
    let cols = self.cols;
    let rows = self.rows;
    let c_row = self.cursor.row;
    let c_col = self.cursor.col;
    match mode {
      0 => {
        self.erase_row_range(c_row, c_col, cols);
        let blank = self.erase_cell();
        let rev = self.next_gen();
        for row in &mut self.active_row_li_mut()[usize::from(c_row + 1)..] {
          row.reset(blank, rev);
        }
      }
      1 => {
        let blank = self.erase_cell();
        let rev = self.next_gen();
        for row in &mut self.active_row_li_mut()[..usize::from(c_row)] {
          row.reset(blank, rev);
        }
        self.erase_row_range(c_row, 0, c_col + 1);
      }
      2 | 3 => {
        let blank = self.erase_cell();
        let rev = self.next_gen();
        for row in self.active_row_li_mut().iter_mut() {
          row.reset(blank, rev);
        }
      }
      _ => {}
    }
    let _ = rows;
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
        self.active_row_li_mut()[usize::from(r)].reset(blank, rev);
      }
      _ => {}
    }
  }

  /// DCH (`CSI n P`): deletes `cnt` characters at cursor, shifting remaining left.
  pub fn delete_chars(&mut self, cnt: u16) {
    let cols = usize::from(self.cols);
    let col = usize::from(self.cursor.col);
    let cnt = usize::from(cnt.max(1)).min(cols.saturating_sub(col));
    if cnt == 0 {
      return;
    }
    let blank = self.erase_cell();
    let rev = self.next_gen();
    let row_idx = usize::from(self.cursor.row);
    let row = &mut self.active_row_li_mut()[row_idx];
    row.cell_li.copy_within(col + cnt..cols, col);
    row.cell_li[cols - cnt..cols].fill(blank);
    row.rev = rev;
  }

  /// ICH (`CSI n @`): inserts `cnt` blanks at cursor, shifting remaining right.
  pub fn insert_chars(&mut self, cnt: u16) {
    let cols = usize::from(self.cols);
    let col = usize::from(self.cursor.col);
    let cnt = usize::from(cnt.max(1)).min(cols.saturating_sub(col));
    if cnt == 0 {
      return;
    }
    let blank = self.erase_cell();
    let rev = self.next_gen();
    let row_idx = usize::from(self.cursor.row);
    let row = &mut self.active_row_li_mut()[row_idx];
    row.cell_li.copy_within(col..cols - cnt, col + cnt);
    row.cell_li[col..col + cnt].fill(blank);
    row.rev = rev;
  }

  /// ECH (`CSI n X`): erases `cnt` characters starting at cursor without moving cursor.
  pub fn erase_chars(&mut self, cnt: u16) {
    let end = self.cursor.col.saturating_add(cnt.max(1)).min(self.cols);
    self.erase_row_range(self.cursor.row, self.cursor.col, end);
  }
}
