use std::{collections::VecDeque, rc::Rc};

use unicode_width::UnicodeWidthChar;

use crate::{
  cell::{Cell, Color, Row, attr, shared_blank_row},
  grapheme::{is_cluster_extend_parts, is_extend_candidate, upgrades_width},
  style::{STYLE_DEFAULT, Style, StyleTable},
};

const MAX_KBD_STACK: usize = 16;
pub(crate) const MAX_OSC_QUEUE: usize = 16;

/// Default horizontal tab stops: every 8 columns, excluding column 0.
fn default_tab_stop_li(cols: u16) -> Vec<u16> {
  (1..=usize::from(cols) / 8)
    .map(|i| (i * 8) as u16)
    .filter(|&c| c < cols)
    .collect()
}

/// Whether `ch` is a CJK ideograph, i.e. one of the code points that are always two columns wide.
///
/// Answering from the block ranges is a couple of compares instead of the binary search
/// `unicode-width` does over its tables, and ideographs are the overwhelming majority of wide
/// characters in practice.
#[inline]
fn is_wide_ideograph(ch: char) -> bool {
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

/// Maps a GL byte to its DEC Special Graphics glyph (`ESC ( 0`); other bytes pass through.
#[must_use]
#[inline]
pub fn dec_special(b: u8) -> char {
  match b {
    b'_' => ' ',
    b'`' => '◆',
    b'a' => '▒',
    b'b' => '␉',
    b'c' => '␌',
    b'd' => '␍',
    b'e' => '␊',
    b'f' => '°',
    b'g' => '±',
    b'h' => '␤',
    b'i' => '␋',
    b'j' => '┘',
    b'k' => '┐',
    b'l' => '┌',
    b'm' => '└',
    b'n' => '┼',
    b'o' => '⎺',
    b'p' => '⎻',
    b'q' => '─',
    b'r' => '⎼',
    b's' => '⎽',
    b't' => '├',
    b'u' => '┤',
    b'v' => '┴',
    b'w' => '┬',
    b'x' => '│',
    b'y' => '≤',
    b'z' => '≥',
    b'{' => 'π',
    b'|' => '≠',
    b'}' => '£',
    b'~' => '·',
    _ => b as char,
  }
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

  /// Blanks the row now sitting at `logical`, mutating it in place when this buffer is its only
  /// owner. A scrolled-out row is normally exclusive, so this avoids both the shared-template
  /// clone (~3 KiB on first write) and the `Rc` allocation churn of unwrap/rewrap.
  fn recycle_slot(&mut self, logical: usize, cols: u16, rev: u64) {
    let p = self.phys(logical);
    if Rc::strong_count(&self.row_li[p]) == 1
      && let Some(row) = Rc::get_mut(&mut self.row_li[p])
      && row.cell_li.len() == usize::from(cols)
    {
      row.reset(Cell::BLANK, rev);
      return;
    }
    self.row_li[p] = shared_blank_row(cols);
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

  #[inline]
  fn fill_row_rc(cols: u16, fill: Cell, rev: u64) -> Rc<Row> {
    if fill.is_blank() {
      shared_blank_row(cols)
    } else {
      Rc::new(Row::filled(cols, fill, rev))
    }
  }

  fn clear_logical_range(&mut self, from: usize, to: usize, cols: u16, fill: Cell, rev: u64) {
    if !fill.is_blank() {
      let replacement = Self::fill_row_rc(cols, fill, rev);
      for logical in from..to {
        let p = self.phys(logical);
        self.row_li[p] = Rc::clone(&replacement);
      }
      return;
    }
    // Blank fill is the overwhelmingly common scroll, and the shared-template handle is only
    // needed on the rare shared-row path inside `recycle_slot`.
    for logical in from..to {
      self.recycle_slot(logical, cols, rev);
    }
  }

  pub fn reset_all(&mut self, cols: u16, fill: Cell, rev: u64) {
    let replacement = Self::fill_row_rc(cols, fill, rev);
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
    if top == 0 && bottom + 1 == n {
      self.head = self.phys(shift);
      // The rows that just scrolled out now occupy logical `n-shift..n`; reset them in place.
      self.clear_logical_range(n - shift, n, cols, fill, rev);
      return;
    }
    // A partial region anchored at row 0 can shift every one of its rows out at once
    // (`shift == bottom + 1`), leaving nothing to copy.
    if shift <= bottom {
      for logical in top..=(bottom - shift) {
        let dst = self.phys(logical);
        let src = self.phys(logical + shift);
        self.row_li[dst] = Rc::clone(&self.row_li[src]);
      }
    }
    self.clear_logical_range(bottom + 1 - shift, bottom + 1, cols, fill, rev);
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
    if top == 0 && bottom + 1 == n {
      self.head = (self.head + n - shift) % n;
      self.clear_logical_range(0, shift, cols, fill, rev);
      return;
    }
    for logical in (top + shift..=bottom).rev() {
      let dst = self.phys(logical);
      let src = self.phys(logical - shift);
      self.row_li[dst] = Rc::clone(&self.row_li[src]);
    }
    self.clear_logical_range(top, top + shift, cols, fill, rev);
  }

  pub fn resize(&mut self, cols: u16, rows: u16, cursor_row: &mut u16, rev: u64) {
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
        *cursor_row = cursor_row.saturating_sub(top_drop as u16);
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

  /// Whether the invoked GL charset is DEC Special Graphics.
  #[must_use]
  #[inline]
  pub fn gl_graphics(&self) -> bool {
    self.charset_li[usize::from(self.gl)] == 0
  }

  /// Maps one byte through the invoked GL charset.
  #[must_use]
  #[inline]
  pub fn map_gl(&self, b: u8) -> char {
    if self.gl_graphics() {
      dec_special(b)
    } else {
      char::from(b)
    }
  }

  /// Designates G0 (`slot == 0`) or G1 (`slot == 1`) as ASCII (`1`) or DEC graphics (`0`).
  pub fn set_charset(&mut self, slot: u8, designator: u8) {
    if let Some(slot) = self.charset_li.get_mut(usize::from(slot)) {
      *slot = u8::from(designator != b'0');
    }
  }

  /// Invokes G1 (`SO`) or G0 (`SI`) as GL.
  #[inline]
  pub fn select_gl(&mut self, g1: bool) {
    self.gl = u8::from(g1);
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

  /// Next horizontal tab stop right of `col`, clamped to the last column.
  #[must_use]
  pub fn next_tab(&self, col: u16) -> u16 {
    self
      .tab_stop_li
      .iter()
      .copied()
      .find(|&c| c > col)
      .unwrap_or(self.cols - 1)
  }

  /// Previous horizontal tab stop left of `col`.
  #[must_use]
  pub fn prev_tab(&self, col: u16) -> u16 {
    self
      .tab_stop_li
      .iter()
      .copied()
      .take_while(|&c| c < col)
      .last()
      .unwrap_or(0)
  }

  /// `HTS (ESC H)`: set a tab stop at `col`.
  pub fn set_tab_stop(&mut self, col: u16) {
    if col >= self.cols {
      return;
    }
    match self.tab_stop_li.binary_search(&col) {
      Ok(_) => {}
      Err(pos) => self.tab_stop_li.insert(pos, col),
    }
  }

  /// `TBC (CSI 0 g)`: clear the tab stop at `col`.
  pub fn clear_tab_stop(&mut self, col: u16) {
    if let Ok(pos) = self.tab_stop_li.binary_search(&col) {
      self.tab_stop_li.remove(pos);
    }
  }

  /// `TBC (CSI 3 g)`: clear every tab stop.
  pub fn clear_all_tab_stop(&mut self) {
    self.tab_stop_li.clear();
    self.tabs_cleared = true;
  }

  /// Opens a `width`-cell gap at the cursor for `IRM` insert mode.
  fn insert_gap(&mut self, width: usize) {
    let cols = usize::from(self.cols);
    let col = usize::from(self.cursor.col);
    if width == 0 || col + width >= cols {
      return;
    }
    let row_idx = usize::from(self.cursor.row);
    let rev = self.next_gen();
    let row = self.row_mut(row_idx);
    if let Some(extra) = row.extra.as_mut() {
      extra.shift_right(col as u16, width as u16, cols as u16);
    }
    row.cell_li.copy_within(col..cols - width, col + width);
    row.cell_li[col..col + width].fill(Cell::BLANK);
    row.clear_gr_range(col, col + width);
    row.occ = cols as u16;
    row.repair_wide_pair(Cell::BLANK);
    row.trim_occ();
    row.mark_dirty(rev);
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

  /// Commits a pending/wide autowrap: marks the current row wrapped and linefeeds to col 0.
  fn commit_wrap(&mut self, rev: u64) {
    let row_idx = usize::from(self.cursor.row);
    let row = self.row_mut(row_idx);
    row.wrapped = true;
    row.mark_dirty(rev);
    self.cursor.col = 0;
    self.linefeed();
  }

  /// Writes a contiguous slice of printable ASCII bytes (`0x20..=0x7E`),
  /// preserving exact wide-cell boundary cleanup and autowrap semantics.
  pub fn put_ascii_run(&mut self, mut byte_li: &[u8]) {
    if byte_li.is_empty() {
      return;
    }
    // Insert mode and DEC Special Graphics need per-scalar handling; both are rare.
    if self.has_mode(term_mode::INSERT) || self.gl_graphics() {
      for &b in byte_li {
        let ch = self.map_gl(b);
        self.put_char(ch);
      }
      return;
    }
    let cols = usize::from(self.cols);
    let autowrap = self.has_mode(term_mode::AUTOWRAP);
    let sid = self.cur_style_id();
    let cur_attr = self.cursor.attr & !(attr::WIDE_CONT | attr::WIDE | attr::HAS_GRAPHEME);
    let has_sgr = sid != STYLE_DEFAULT || cur_attr != 0;

    while !byte_li.is_empty() {
      if self.cursor.wrap_pending {
        if autowrap {
          let rev = self.next_gen();
          self.commit_wrap(rev);
        } else {
          self.cursor.wrap_pending = false;
        }
      }

      let col = usize::from(self.cursor.col);
      let row_idx = usize::from(self.cursor.row);
      let avail = cols - col;
      let take = byte_li.len().min(avail);
      let chunk = &byte_li[..take];
      let end = col + take;

      let rev = self.next_gen();
      let row = self.row_mut(row_idx);
      row.clear_gr_range(col, end);
      if row.cell_li[col].is_wide_cont() && col > 0 {
        row.cell_li[col - 1] = Cell::BLANK;
        row.clear_gr((col - 1) as u16);
      }
      if row.cell_li[end - 1].width() == 2 && end < cols {
        row.cell_li[end] = Cell::BLANK;
        row.clear_gr(end as u16);
      }
      let dst_li = &mut row.cell_li[col..end];
      if has_sgr {
        // Styled runs are visible regardless of spaces, so skip the per-byte test.
        for (dst, &b) in dst_li.iter_mut().zip(chunk) {
          *dst = Cell::new(char::from(b), sid, cur_attr);
        }
        row.occ = row.occ.max(end as u16);
        if usize::from(row.occ) > end && row.cell_li[usize::from(row.occ) - 1].is_blank() {
          row.trim_occ();
        }
      } else if cur_attr == 0 {
        // Plain text with the default rendition: constant `attr`/`style_id` lets the fill
        // vectorize to one wide store per four cells instead of three stores per cell.
        let last_vis = chunk
          .iter()
          .rposition(|&b| b != b' ')
          .map_or(0, |idx| col + idx + 1);
        for (dst, &b) in dst_li.iter_mut().zip(chunk) {
          *dst = Cell::new(char::from(b), STYLE_DEFAULT, 0);
        }
        if last_vis > usize::from(row.occ) {
          row.occ = last_vis as u16;
        } else if end + 1 >= usize::from(row.occ) {
          row.trim_occ();
        }
      } else {
        // Locate the last visible cell once so the fill loop stays a plain store loop; terminal
        // runs are almost always all-visible, where this is a single backward compare.
        let last_vis = chunk
          .iter()
          .rposition(|&b| b != b' ')
          .map_or(0, |idx| col + idx + 1);
        for (dst, &b) in dst_li.iter_mut().zip(chunk) {
          *dst = Cell::new(char::from(b), sid, cur_attr);
        }
        if last_vis > usize::from(row.occ) {
          row.occ = last_vis as u16;
        } else if end + 1 >= usize::from(row.occ) {
          row.trim_occ();
        }
      }
      row.mark_dirty(rev);
      self.last_ch = char::from(chunk[take - 1]);

      if end >= cols {
        self.cursor.col = (cols - 1) as u16;
        self.cursor.wrap_pending = autowrap;
        if !autowrap && byte_li.len() > take {
          let last = byte_li[byte_li.len() - 1];
          let rev_last = self.next_gen();
          let row_tail = self.row_mut(row_idx);
          row_tail.set_cell(cols - 1, Cell::new(char::from(last), sid, cur_attr));
          row_tail.mark_dirty(rev_last);
          self.last_ch = char::from(last);
          break;
        }
      } else {
        self.cursor.col = end as u16;
      }
      byte_li = &byte_li[take..];
    }
  }

  /// Writes a valid UTF-8 text run while hoisting grid lookups and batching `row.rev` updates.
  pub fn put_utf8_run(&mut self, text: &str) {
    if text.is_empty() {
      return;
    }
    let cols = usize::from(self.cols);
    let autowrap = self.has_mode(term_mode::AUTOWRAP);
    let sid = self.cur_style_id();
    let cur_attr = self.cursor.attr & !(attr::WIDE_CONT | attr::WIDE | attr::HAS_GRAPHEME);
    let insert_mode = self.has_mode(term_mode::INSERT);
    // Preserve ZWJ state across chunk boundaries when preceded immediately by U+200D.
    let mut after_zwj = self.last_ch == '\u{200D}';
    let mut chars = text.chars().peekable();

    while let Some(ch) = chars.next() {
      // Combining marks, variation selectors, ZWJ sequences and flag halves join the cell to the
      // left of the cursor instead of consuming a column of their own.
      // Ideographs are never extend candidates, so the common wide glyph skips that scan.
      if !ch.is_ascii()
        && !is_wide_ideograph(ch)
        && (after_zwj || is_extend_candidate(ch))
        && self.try_attach_cluster(ch)
      {
        after_zwj = ch == '\u{200D}';
        self.last_ch = ch;
        continue;
      }
      after_zwj = false;
      let mut w = if ch.is_ascii() {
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
          let rev = self.next_gen();
          self.commit_wrap(rev);
        } else {
          self.cursor.wrap_pending = false;
        }
      }
      if w == 2 && cols >= 2 && usize::from(self.cursor.col) + 1 >= cols {
        if autowrap {
          let rev = self.next_gen();
          // A wide glyph that does not fit wraps before being stored, keeping the last column.
          self.commit_wrap(rev);
        } else {
          continue;
        }
      }

      let row_idx = usize::from(self.cursor.row);
      if insert_mode {
        self.insert_gap(usize::from(w));
      }
      let rev = self.next_gen();
      let mut col = usize::from(self.cursor.col);
      let mut wrap_pending = false;
      let mut cur = ch;
      // One row borrow for the whole same-row run: no `Rc::make_mut` or active-buffer lookup per
      // scalar. `mark_dirty` is deferred to the end of the run because `rev` is constant here.
      {
        let row = self.row_mut(row_idx);
        loop {
          if row.cell_li[col].is_wide_cont() && col > 0 {
            row.set_cell(col - 1, Cell::BLANK);
          } else if row.cell_li[col].width() == 2 && col + 1 < cols {
            row.set_cell(col + 1, Cell::BLANK);
          }

          if w == 2 && col + 1 < cols {
            if row.cell_li[col + 1].width() == 2 && col + 2 < cols {
              row.set_cell(col + 2, Cell::BLANK);
            }
            row.set_wide_pair(
              col,
              Cell::wide(cur, sid, cur_attr),
              Cell::wide_cont(sid, cur_attr),
            );
            col += 2;
          } else {
            row.set_cell(col, Cell::new(cur, sid, cur_attr));
            col += 1;
          }
          if col >= cols {
            col = cols - 1;
            wrap_pending = autowrap;
            break;
          }

          // Stay on this row while the next scalar is a plain single-cell write. Clusters, insert
          // mode and pre-glyph wrapping all need the cursor or a fresh borrow, so hand them back
          // to the outer loop instead of paying for them per scalar.
          if insert_mode {
            break;
          }
          let Some(&next) = chars.peek() else {
            break;
          };
          let next_w = if next.is_ascii() {
            u8::from(next >= ' ' && next != '\x7F')
          } else {
            width_bucket(next)
          };
          if next_w == 0
            || (!next.is_ascii() && !is_wide_ideograph(next) && is_extend_candidate(next))
            || (next_w == 2 && cols >= 2 && col + 1 >= cols)
          {
            break;
          }
          let _ = chars.next();
          cur = next;
          w = next_w;
        }
        row.mark_dirty(rev);
      }
      self.cursor.col = col as u16;
      self.cursor.wrap_pending = wrap_pending;
      self.last_ch = cur;
    }
  }

  /// Attaches `ch` to the grapheme cluster left of the cursor when UAX #29 says it extends it.
  ///
  /// Returns `true` when the scalar was consumed; the cursor keeps its column, except when `U+FE0F`
  /// upgrades a narrow base to emoji presentation and the cell grows to two columns.
  pub fn try_attach_cluster(&mut self, ch: char) -> bool {
    let col = usize::from(self.cursor.col);
    if col == 0 && !self.cursor.wrap_pending {
      return false;
    }
    let row_idx = usize::from(self.cursor.row);
    let mut head = if self.cursor.wrap_pending {
      col
    } else {
      col - 1
    };
    {
      let row = self.row(row_idx);
      if row.cell_li[head].is_wide_cont() {
        if head == 0 {
          return false;
        }
        head -= 1;
      }
      let cell = row.cell_li[head];
      if cell.ch == ' ' && !cell.has_grapheme() {
        return false;
      }
      let extra = row.gr_at(head as u16).unwrap_or("");
      if !is_cluster_extend_parts(ch, cell.ch, extra) {
        return false;
      }
    }
    let cols = usize::from(self.cols);
    let base_cell = self.row(row_idx).cell_li[head];
    let upgrade = upgrades_width(ch, base_cell.ch) && base_cell.width() == 1 && head + 1 < cols;
    let rev = self.next_gen();
    let wrapped = self.has_mode(term_mode::AUTOWRAP);
    let mut cursor_after: Option<(u16, bool)> = None;
    {
      let row = self.row_mut(row_idx);
      row.push_gr(head as u16, ch);
      if upgrade {
        let cont_attr = row.cell_li[head].attr | attr::WIDE | attr::HAS_GRAPHEME;
        row.cell_li[head].attr = cont_attr;
        let sid = row.cell_li[head].style_id;
        row.clear_gr((head + 1) as u16);
        row.cell_li[head + 1] = Cell::wide_cont(sid, cont_attr);
        row.occ = row.occ.max((head + 2) as u16);
        // `head + 1` may have been a wide head whose continuation now has no
        // lead; repair it and trim `occ` in case that was the row's last cell.
        row.repair_wide_pair(Cell::BLANK);
        row.trim_occ();
        cursor_after = Some(if head + 2 >= cols {
          ((cols - 1) as u16, wrapped)
        } else {
          ((head + 2) as u16, false)
        });
      }
      row.mark_dirty(rev);
    }
    if let Some((col_after, at_end)) = cursor_after {
      self.cursor.col = col_after;
      if at_end {
        self.cursor.wrap_pending = true;
      }
    }
    true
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
    let mut buf = [0u8; 4];
    self.put_utf8_run(ch.encode_utf8(&mut buf));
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
  pub fn erase_chars(&mut self, cnt: u16) {
    let end = self.cursor.col.saturating_add(cnt.max(1)).min(self.cols);
    self.erase_row_range(self.cursor.row, self.cursor.col, end);
  }
}
