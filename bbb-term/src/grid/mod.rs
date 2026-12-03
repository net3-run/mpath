use std::{collections::VecDeque, rc::Rc};

use unicode_width::UnicodeWidthChar;

use crate::{
  cell::{Cell, Color, Row},
  style::{Style, StyleTable},
};

mod charset;
mod edit;
mod rowbuf;
mod scroll;
mod tab;
mod write;

pub use rowbuf::RowBuf;
use tab::default_tab_stop_li;

const MAX_KBD_STACK: usize = 16;
pub(crate) const MAX_OSC_QUEUE: usize = 16;
/// Whether `ch` is a CJK ideograph, i.e. one of the code points that are always two columns wide.
///
/// Answering from the block ranges is a couple of compares instead of the binary search
/// `unicode-width` does over its tables, and ideographs are the overwhelming majority of wide
/// characters in practice.
#[inline]
pub(super) fn is_wide_ideograph(ch: char) -> bool {
  matches!(
    ch,
    '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}' | '\u{20000}'..='\u{2FFFD}' | '\u{30000}'..='\u{3FFFD}'
  )
}

/// Width bucket (`0` = ignore, `1` = narrow, `2` = wide) used by the write paths.
#[inline]
pub(crate) fn width_bucket(ch: char) -> u8 {
  if is_wide_ideograph(ch) {
    return 2;
  }
  // A regional indicator is half of a flag and occupies one full cell of a two-column glyph.
  if matches!(ch, '\u{1F1E6}'..='\u{1F1FF}') {
    return 2;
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
  /// `IRM` (`CSI 4 h`): printable characters insert instead of overwrite.
  pub const INSERT: u16 = 1 << 10;
  /// `DECSCNM` (`CSI ? 5 h`): whole-screen reverse video.
  pub const REVERSE_VIDEO: u16 = 1 << 11;
  /// `?1007`: alternate scroll sends cursor keys on the alternate screen.
  pub const ALT_SCROLL: u16 = 1 << 12;
  pub const DEFAULT_FLAGS: u16 = AUTOWRAP | CURSOR_VISIBLE;
}
/// Active cursor coordinates and current SGR rendition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Cursor {
  pub col: u16,
  pub row: u16,
  pub fg: u32,
  pub bg: u32,
  pub ul: u32,
  pub attr: u16,
  pub wrap_pending: bool,
}

impl Cursor {
  /// Resets foreground/background/underline colors and text attributes to default.
  #[inline]
  pub fn reset_sgr(&mut self) {
    self.fg = Color::DEFAULT.0;
    self.bg = Color::DEFAULT.0;
    self.ul = Color::DEFAULT.0;
    self.attr = 0;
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
  /// Interned renditions referenced by the cells of both buffers.
  pub style_tab: StyleTable,
  /// G0/G1 charset designators (`0` = DEC Special Graphics, `1` = ASCII).
  pub charset_li: [u8; 2],
  /// Which of G0/G1 is invoked as GL (`SO` selects 1, `SI` selects 0).
  pub gl: u8,
  /// Sorted horizontal tab stops (columns); empty means no stops left of the margin.
  pub tab_stop_li: Vec<u16>,
  /// True once `TBC 3` cleared every tab stop, so `resize` must not recreate defaults.
  tabs_cleared: bool,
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
      style_tab: StyleTable::new(),
      charset_li: [1, 1],
      gl: 0,
      tab_stop_li: default_tab_stop_li(cols),
      tabs_cleared: false,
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

  /// Interns the cursor's current rendition and returns its screen-local style id.
  #[inline]
  pub fn cur_style_id(&mut self) -> u16 {
    self.style_tab.intern(Style {
      fg: self.cursor.fg,
      bg: self.cursor.bg,
      ul: self.cursor.ul,
    })
  }

  /// Resolves the rendition of one stored cell.
  #[must_use]
  #[inline]
  pub fn style_of(&self, cell: &Cell) -> Style {
    self.style_tab.get(cell.style_id)
  }

  /// Resolves the rendition of the cell at `(row, col)` of the active screen.
  #[must_use]
  #[inline]
  pub fn cell_style(&self, row: usize, col: usize) -> Style {
    self.style_tab.get(self.row(row).cell_li[col].style_id)
  }
  /// Top row `CUU`/`CPL` may not cross: the scroll top once the cursor has reached the region.
  ///
  /// xterm keeps a cursor that already sits inside (or below) the scrolling region from escaping
  /// above the top margin even when `DECOM` is reset, so a shell prompt inside a `DECSTBM` region
  /// cannot be walked out of it with `CSI A`.
  #[must_use]
  #[inline]
  pub fn row_floor(&self) -> u16 {
    if self.cursor.row >= self.scroll_top {
      self.scroll_top
    } else {
      0
    }
  }

  /// Bottom row `CUD`/`CNL` may not cross: the scroll bottom until the cursor drops below it.
  #[must_use]
  #[inline]
  pub fn row_ceil(&self) -> u16 {
    if self.cursor.row <= self.scroll_bottom {
      self.scroll_bottom
    } else {
      self.rows - 1
    }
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

  /// Splits the active row buffer from the style table so a decoder can write cells and intern
  /// their renditions at the same time without a second screen borrow.
  #[inline]
  pub(crate) fn buf_and_style(&mut self) -> (&mut RowBuf, &mut StyleTable) {
    let Self {
      cols,
      rows,
      primary_buf,
      alt_buf,
      mode,
      style_tab,
      ..
    } = self;
    let (col_cnt, row_cnt) = (*cols, *rows);
    let buf = if (*mode & term_mode::ALT_SCREEN) != 0 {
      alt_buf.get_or_insert_with(|| RowBuf::blank(col_cnt, row_cnt))
    } else {
      primary_buf
    };
    (buf, style_tab)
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
  /// Current blank fill cell preserving active SGR background if non-default.
  #[must_use]
  #[inline]
  pub fn erase_cell(&mut self) -> Cell {
    let sid = self.style_tab.intern_fg_bg(0, self.cursor.bg);
    Cell::blank_with(sid, 0)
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
    let mut pri_row = if is_alt {
      self.saved_primary.row.min(self.rows - 1)
    } else {
      self.cursor.row
    };
    let mut alt_row = self.cursor.row;
    self.primary_buf.resize(cols, rows, &mut pri_row, rev);
    if let Some(ref mut alt) = self.alt_buf {
      alt.resize(cols, rows, &mut alt_row, rev);
    }
    self.cursor.row = if is_alt { alt_row } else { pri_row };
    if is_alt {
      self.saved_primary.row = pri_row;
    }
    self.cols = cols;
    self.rows = rows;
    self.tab_stop_li.retain(|&c| c < cols);
    if self.tab_stop_li.is_empty() && !self.tabs_cleared {
      self.tab_stop_li = default_tab_stop_li(cols);
      self.tabs_cleared = false;
    }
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
    self.charset_li = [1, 1];
    self.gl = 0;
    self.tab_stop_li = default_tab_stop_li(cols);
    self.tabs_cleared = false;
    self.kbd_primary_li.clear();
    self.kbd_alt_li.clear();
    self.modify_other_keys = 0;
    self.last_ch = ' ';
  }

  /// Soft terminal reset (DECSTR `CSI ! p`) preserving cell contents.
  pub fn soft_reset(&mut self) {
    self.cursor.fg = 0;
    self.cursor.bg = 0;
    self.cursor.ul = 0;
    self.cursor.attr = 0;
    self.cursor.wrap_pending = false;
    self.cursor_style = 0;
    self.saved_primary = Cursor::default();
    self.saved_alt = Cursor::default();
    self.scroll_top = 0;
    self.scroll_bottom = self.rows - 1;
    self.mode = (self.mode & term_mode::ALT_SCREEN) | term_mode::DEFAULT_FLAGS;
    self.mouse_mode = 0;
    self.charset_li = [1, 1];
    self.gl = 0;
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
}
