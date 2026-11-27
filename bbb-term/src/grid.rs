use std::{
  collections::VecDeque,
  mem,
  rc::Rc,
};

use unicode_width::UnicodeWidthChar;

use crate::cell::{Cell, Row, attr, shared_blank_row};

const MAX_KBD_STACK: usize = 16;
pub(crate) const MAX_OSC_QUEUE: usize = 16;

/// Display width of a non-ASCII `char` without the full `unicode-width` range search.
///
/// CJK ideographs (the overwhelming majority of wide characters in practice) are all width 2, and
/// the range test is a couple of compares instead of a binary search over the width tables.
#[inline]
fn wide_width_fast(ch: char) -> Option<u8> {
  match ch {
    '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}' | '\u{20000}'..='\u{2FFFD}'
    | '\u{30000}'..='\u{3FFFD}' => Some(2),
    _ => None,
  }
}

/// Width bucket (`0` = ignore, `1` = narrow, `2` = wide) used by the write paths.
#[inline]
fn width_bucket(ch: char) -> u8 {
  if let Some(w) = wide_width_fast(ch) {
    return w;
  }
  match ch.width() {
    None | Some(0) => 0,
    Some(1) => 1,
    Some(_) => 2,
  }
}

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

/// Copy-on-write ring buffer of shared terminal rows providing O(1) full-screen scrolling
/// and O(R) `Rc` pointer screen snapshots.
#[derive(Clone, Debug)]
pub struct RowBuf {
  row_li: Vec<Rc<Row>>,
  head: usize,
}

impl PartialEq for RowBuf {
  fn eq(&self, other: &Self) -> bool {
    self.row_li.len() == other.row_li.len()
      && self
        .iter()
        .zip(other.iter())
        .all(|(a, b)| Rc::ptr_eq(a, b) || **a == **b)
  }
}

impl Eq for RowBuf {}

impl RowBuf {
  #[must_use]
  pub fn blank(cols: u16, rows: u16) -> Self {
    let row = shared_blank_row(cols);
    Self {
      row_li: vec![row; usize::from(rows)],
      head: 0,
    }
  }

  #[must_use]
  #[inline]
  pub fn len(&self) -> usize {
    self.row_li.len()
  }

  #[must_use]
  #[inline]
  pub fn is_empty(&self) -> bool {
    self.row_li.is_empty()
  }

  #[inline]
  fn phys(&self, logical: usize) -> usize {
    let n = self.row_li.len();
    let p = self.head + logical;
    if p >= n { p - n } else { p }
  }

  #[must_use]
  #[inline]
  pub fn row(&self, logical: usize) -> &Row {
    let p = self.phys(logical);
    &self.row_li[p]
  }

  #[must_use]
  #[inline]
  pub fn row_rc(&self, logical: usize) -> &Rc<Row> {
    let p = self.phys(logical);
    &self.row_li[p]
  }

  #[must_use]
  #[inline]
  pub fn get_rc(&self, logical: usize) -> Option<&Rc<Row>> {
    if logical >= self.row_li.len() {
      None
    } else {
      Some(&self.row_li[self.phys(logical)])
    }
  }

  #[inline]
  pub fn row_mut(&mut self, logical: usize) -> &mut Row {
    let p = self.phys(logical);
    Rc::make_mut(&mut self.row_li[p])
  }

  /// Takes the rows at logical `0..cnt`, which the caller is about to overwrite, as owned blank
  /// rows that a later write can mutate in place.
  ///
  /// Only rows this buffer alone references can be taken (`Rc::strong_count == 1`); anything shared
  /// is left alone and the caller falls back to the shared blank template.
  fn take_owned_li(&mut self, cnt: usize, cols: u16, rev: u64, fallback: &Rc<Row>) -> Vec<Rc<Row>> {
    let mut owned_li = Vec::new();
    for logical in 0..cnt {
      let p = self.phys(logical);
      if Rc::strong_count(&self.row_li[p]) != 1 {
        continue;
      }
      let taken = mem::replace(&mut self.row_li[p], Rc::clone(fallback));
      if let Ok(mut owned) = Rc::try_unwrap(taken)
        && owned.cell_li.len() == usize::from(cols)
      {
        owned.reset(Cell::BLANK, rev);
        owned_li.push(Rc::new(owned));
      }
    }
    owned_li
  }

  #[inline]
  pub fn set_rc(&mut self, logical: usize, row: Rc<Row>) {
    let p = self.phys(logical);
    self.row_li[p] = row;
  }

  /// Iterates logical rows in visual top-to-bottom order without rotating.
  #[inline]
  pub fn iter(&self) -> impl Iterator<Item = &Rc<Row>> {
    let (tail, wrap_head) = self.row_li.split_at(self.head);
    wrap_head.iter().chain(tail.iter())
  }

  fn normalize(&mut self) {
    if self.head != 0 {
      self.row_li.rotate_left(self.head);
      self.head = 0;
    }
  }

  pub fn reset_all(&mut self, cols: u16, fill: Cell, rev: u64) {
    let replacement = if fill.is_blank() {
      shared_blank_row(cols)
    } else {
      Rc::new(Row::filled(cols, fill, rev))
    };
    self.row_li.fill(replacement);
    self.head = 0;
  }

  pub fn scroll_up(
    &mut self,
    top: usize,
    bottom: usize,
    shift: usize,
    cols: u16,
    fill: Cell,
    rev: u64,
  ) {
    let n = self.row_li.len();
    let replacement = if fill.is_blank() {
      shared_blank_row(cols)
    } else {
      Rc::new(Row::filled(cols, fill, rev))
    };
    if top == 0 && bottom + 1 == n {
      // The rows leaving the region are ours whenever nothing else holds them, so clearing one is
      // far cheaper than cloning the shared blank template on the first write into a new blank row
      // (a 200-column template clone is ~3 KiB per scrolled line).
      let mut recycled_li = if fill.is_blank() {
        self.take_owned_li(shift, cols, rev, &replacement)
      } else {
        Vec::new()
      };
      for logical in 0..shift {
        let p = self.phys(logical);
        self.row_li[p] = recycled_li
          .pop()
          .unwrap_or_else(|| Rc::clone(&replacement));
      }
      self.head = self.phys(shift);
      return;
    }
    for logical in top..=(bottom - shift) {
      let dst = self.phys(logical);
      let src = self.phys(logical + shift);
      self.row_li[dst] = Rc::clone(&self.row_li[src]);
    }
    for logical in (bottom + 1 - shift)..=bottom {
      let dst = self.phys(logical);
      self.row_li[dst] = Rc::clone(&replacement);
    }
  }

  pub fn scroll_down(
    &mut self,
    top: usize,
    bottom: usize,
    shift: usize,
    cols: u16,
    fill: Cell,
    rev: u64,
  ) {
    let n = self.row_li.len();
    let replacement = if fill.is_blank() {
      shared_blank_row(cols)
    } else {
      Rc::new(Row::filled(cols, fill, rev))
    };
    if top == 0 && bottom + 1 == n {
      // Mirror of `scroll_up`: the rows pushed off the bottom are recycled into the rows blanked at
      // the top so a later write does not have to clone the shared blank template.
      self.head = (self.head + n - shift) % n;
      let mut recycled_li = if fill.is_blank() {
        self.take_owned_li(shift, cols, rev, &replacement)
      } else {
        Vec::new()
      };
      for logical in 0..shift {
        let p = self.phys(logical);
        self.row_li[p] = recycled_li
          .pop()
          .unwrap_or_else(|| Rc::clone(&replacement));
      }
      return;
    }
    for logical in (top + shift..=bottom).rev() {
      let dst = self.phys(logical);
      let src = self.phys(logical - shift);
      self.row_li[dst] = Rc::clone(&self.row_li[src]);
    }
    for logical in top..(top + shift) {
      let dst = self.phys(logical);
      self.row_li[dst] = Rc::clone(&replacement);
    }
  }

  pub fn resize(
    &mut self,
    cols: u16,
    rows: u16,
    cursor_row: &mut u16,
    rev: u64,
    clamp_cursor: bool,
  ) {
    self.normalize();
    let blank = shared_blank_row(cols);
    let target_cols = usize::from(cols);
    for slot in &mut self.row_li {
      if slot.cell_li.len() != target_cols {
        if slot.is_blank_cells() {
          *slot = Rc::clone(&blank);
        } else {
          Rc::make_mut(slot).resize(cols, rev);
        }
      }
    }
    let target_rows = usize::from(rows);
    if self.row_li.len() < target_rows {
      self.row_li.resize_with(target_rows, || Rc::clone(&blank));
    } else if self.row_li.len() > target_rows {
      let excess = self.row_li.len() - target_rows;
      let top_drop = excess.min(usize::from(*cursor_row).saturating_sub(usize::from(rows - 1)));
      if top_drop > 0 {
        self.row_li.drain(0..top_drop);
        if clamp_cursor {
          *cursor_row = cursor_row.saturating_sub(top_drop as u16);
        }
      }
      self.row_li.truncate(target_rows);
    }
  }
}

/// Complete deterministic terminal screen buffer (primary + lazy alternate screen).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screen {
  pub cols: u16,
  pub rows: u16,
  primary_buf: RowBuf,
  alt_buf: Option<RowBuf>,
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
  /// Creates a clean `cols x rows` terminal screen with lazily allocated alternate screen.
  #[must_use]
  pub fn new(cols: u16, rows: u16) -> Self {
    let cols = cols.max(1);
    let rows = rows.max(1);
    Self {
      cols,
      rows,
      primary_buf: RowBuf::blank(cols, rows),
      alt_buf: None,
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

  /// Ensures the alternate screen buffer is initialized when needed.
  #[inline]
  pub fn ensure_alt_buf(&mut self) {
    if self.alt_buf.is_none() {
      self.alt_buf = Some(RowBuf::blank(self.cols, self.rows));
    }
  }

  /// Read-only reference to the active row ring buffer.
  #[must_use]
  #[inline]
  pub fn active_buf(&self) -> &RowBuf {
    if self.is_alt_screen() {
      match &self.alt_buf {
        Some(buf) => buf,
        None => &self.primary_buf,
      }
    } else {
      &self.primary_buf
    }
  }

  /// Mutable reference to the active row ring buffer (lazily allocating alt screen if active).
  #[inline]
  pub fn active_buf_mut(&mut self) -> &mut RowBuf {
    if self.is_alt_screen() {
      let cols = self.cols;
      let rows = self.rows;
      self
        .alt_buf
        .get_or_insert_with(|| RowBuf::blank(cols, rows))
    } else {
      &mut self.primary_buf
    }
  }

  /// Logical row iterator for the active screen.
  #[inline]
  pub fn active_row_iter(&self) -> impl Iterator<Item = &Rc<Row>> {
    self.active_buf().iter()
  }

  /// Returns read-only access to row `idx` on the active screen.
  #[must_use]
  #[inline]
  pub fn row(&self, idx: usize) -> &Row {
    self.active_buf().row(idx)
  }

  /// Returns read-only `Rc<Row>` handle for row `idx` on the active screen.
  #[must_use]
  #[inline]
  pub fn row_rc(&self, idx: usize) -> &Rc<Row> {
    self.active_buf().row_rc(idx)
  }

  /// Copy-on-write mutable access to row `idx` on the active screen.
  #[inline]
  pub fn row_mut(&mut self, idx: usize) -> &mut Row {
    self.active_buf_mut().row_mut(idx)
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
    let has_sgr = fg != 0 || bg != 0 || cur_attr != 0;

    while !bytes.is_empty() {
      if self.cursor.wrap_pending {
        if autowrap {
          let rev = self.next_gen();
          let row_idx = usize::from(self.cursor.row);
          let row = self.row_mut(row_idx);
          row.wrapped = true;
          row.mark_dirty(rev);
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
      let row = self.row_mut(row_idx);
      if row.cell_li[col].is_wide_cont() && col > 0 {
        row.cell_li[col - 1] = Cell::BLANK;
      }
      if row.cell_li[end - 1].width == 2 && end < cols {
        row.cell_li[end] = Cell::BLANK;
      }
      let mut any_visible = has_sgr;
      for (dst, &b) in row.cell_li[col..end].iter_mut().zip(chunk) {
        if b != b' ' {
          any_visible = true;
        }
        *dst = Cell::new(char::from(b), fg, bg, cur_attr, 1);
      }
      if any_visible {
        row.occ = row.occ.max(end as u16);
      } else if end >= usize::from(row.occ) {
        row.trim_occ();
      }
      row.mark_dirty(rev);
      self.last_ch = char::from(chunk[take - 1]);

      if end >= cols {
        self.cursor.col = (cols - 1) as u16;
        self.cursor.wrap_pending = autowrap;
        if !autowrap && bytes.len() > take {
          let last = bytes[bytes.len() - 1];
          let rev_last = self.next_gen();
          let row_tail = self.row_mut(row_idx);
          row_tail.set_cell(cols - 1, Cell::new(char::from(last), fg, bg, cur_attr, 1));
          row_tail.mark_dirty(rev_last);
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
        width_bucket(ch)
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
          let row = self.row_mut(row_idx);
          row.wrapped = true;
          row.mark_dirty(r);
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
          let row = self.row_mut(row_idx);
          row.set_cell(col_idx, Cell::BLANK);
          row.wrapped = true;
          row.mark_dirty(r);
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
      let row = self.row_mut(row_idx);
      if row.cell_li[col].is_wide_cont() && col > 0 {
        row.set_cell(col - 1, Cell::BLANK);
      } else if row.cell_li[col].width == 2 && col + 1 < cols {
        row.set_cell(col + 1, Cell::BLANK);
      }

      if w == 2 && col + 1 < cols {
        if row.cell_li[col + 1].width == 2 && col + 2 < cols {
          row.set_cell(col + 2, Cell::BLANK);
        }
        row.set_wide_pair(
          col,
          Cell::new(ch, fg, bg, cur_attr, 2),
          Cell::new(' ', fg, bg, cur_attr | attr::WIDE_CONT, 0),
        );
        row.mark_dirty(rev);
        if col + 2 >= cols {
          self.cursor.col = (cols - 1) as u16;
          self.cursor.wrap_pending = autowrap;
        } else {
          self.cursor.col = (col + 2) as u16;
        }
      } else {
        row.set_cell(col, Cell::new(ch, fg, bg, cur_attr, 1));
        row.mark_dirty(rev);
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

  /// Resizes primary and (if initialized) alternate buffers, clamping cursor and scroll margins.
  pub fn resize(&mut self, cols: u16, rows: u16) {
    let cols = cols.max(1);
    let rows = rows.max(1);
    if self.cols == cols && self.rows == rows {
      return;
    }
    let rev = self.next_gen();
    let is_alt = self.is_alt_screen();
    let mut cur_row = self.cursor.row;
    self
      .primary_buf
      .resize(cols, rows, &mut cur_row, rev, !is_alt);
    if let Some(ref mut alt) = self.alt_buf {
      alt.resize(cols, rows, &mut cur_row, rev, is_alt);
    }
    self.cursor.row = cur_row;
    self.cols = cols;
    self.rows = rows;
    self.scroll_top = 0;
    self.scroll_bottom = rows - 1;
    self.cursor.col = self.cursor.col.min(cols - 1);
    self.cursor.row = self.cursor.row.min(rows - 1);
    self.cursor.wrap_pending = false;
  }

  /// Switches between primary and alternate screens, lazily allocating alternate rows on first use.
  pub fn set_alt_screen(&mut self, enable: bool, clear_alt: bool) {
    if enable == self.is_alt_screen() {
      return;
    }
    let rev = self.next_gen();
    if enable {
      self.saved_primary = self.cursor;
      self.set_mode(term_mode::ALT_SCREEN, true);
      self.ensure_alt_buf();
      if clear_alt {
        let cols = self.cols;
        if let Some(ref mut alt) = self.alt_buf {
          alt.reset_all(cols, Cell::BLANK, rev);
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
    let cols = self.cols;
    self.primary_buf.reset_all(cols, Cell::BLANK, rev);
    self.alt_buf = None;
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

  /// Writes one printable Unicode scalar at the cursor, handling autowrap and CJK wide glyphs.
  pub fn put_char(&mut self, ch: char) {
    let width = width_bucket(ch);
    if width == 0 {
      return;
    }
    self.last_ch = ch;
    if self.cursor.wrap_pending {
      if self.has_mode(term_mode::AUTOWRAP) {
        let rev = self.next_gen();
        let row_idx = usize::from(self.cursor.row);
        let row = self.row_mut(row_idx);
        row.wrapped = true;
        row.mark_dirty(rev);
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
        let row = self.row_mut(row_idx);
        row.set_cell(col_idx, Cell::BLANK);
        row.wrapped = true;
        row.mark_dirty(rev);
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

    let row = self.row_mut(row_idx);
    if row.cell_li[col].is_wide_cont() && col > 0 {
      row.set_cell(col - 1, Cell::BLANK);
    } else if row.cell_li[col].width == 2 && col + 1 < cols {
      row.set_cell(col + 1, Cell::BLANK);
    }

    if width == 2 && col + 1 < cols {
      if row.cell_li[col + 1].width == 2 && col + 2 < cols {
        row.set_cell(col + 2, Cell::BLANK);
      }
      row.set_wide_pair(
        col,
        Cell::new(ch, fg, bg, cur_attr, 2),
        Cell::new(' ', fg, bg, cur_attr | attr::WIDE_CONT, 0),
      );
      row.mark_dirty(rev);
      if col + 2 >= cols {
        self.cursor.col = (cols - 1) as u16;
        self.cursor.wrap_pending = self.has_mode(term_mode::AUTOWRAP);
      } else {
        self.cursor.col = (col + 2) as u16;
      }
    } else {
      row.set_cell(col, Cell::new(ch, fg, bg, cur_attr, 1));
      row.mark_dirty(rev);
      if col + 1 >= cols {
        self.cursor.wrap_pending = self.has_mode(term_mode::AUTOWRAP);
      } else {
        self.cursor.col = (col + 1) as u16;
      }
    }
  }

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
    row.repair_wide_pair(blank);
    if blank.is_blank() {
      if end >= usize::from(row.occ) {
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
        let template = if blank.is_blank() {
          shared_blank_row(cols)
        } else {
          Rc::new(Row::filled(cols, blank, rev))
        };
        let buf = self.active_buf_mut();
        for r in usize::from(c_row + 1)..rows {
          buf.set_rc(r, Rc::clone(&template));
        }
      }
      1 => {
        let rev = self.next_gen();
        let template = if blank.is_blank() {
          shared_blank_row(cols)
        } else {
          Rc::new(Row::filled(cols, blank, rev))
        };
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
        if blank.is_blank() {
          self
            .active_buf_mut()
            .set_rc(usize::from(r), shared_blank_row(cols));
        } else {
          self
            .active_buf_mut()
            .set_rc(usize::from(r), Rc::new(Row::filled(cols, blank, rev)));
        }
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
    let row = self.row_mut(row_idx);
    row.cell_li.copy_within(col + cnt..cols, col);
    row.cell_li[cols - cnt..cols].fill(blank);
    row.repair_wide_pair(blank);
    row.occ = cols as u16;
    row.trim_occ();
    row.mark_dirty(rev);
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
    let row = self.row_mut(row_idx);
    row.cell_li.copy_within(col..cols - cnt, col + cnt);
    row.cell_li[col..col + cnt].fill(blank);
    row.repair_wide_pair(blank);
    row.occ = cols as u16;
    row.trim_occ();
    row.mark_dirty(rev);
  }

  /// ECH (`CSI n X`): erases `cnt` characters starting at cursor without moving cursor.
  pub fn erase_chars(&mut self, cnt: u16) {
    let end = self.cursor.col.saturating_add(cnt.max(1)).min(self.cols);
    self.erase_row_range(self.cursor.row, self.cursor.col, end);
  }
}
