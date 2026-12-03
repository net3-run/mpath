use std::{
  cell::{Cell as StdCell, RefCell},
  mem::size_of,
  rc::Rc,
  slice,
};

use ihash::hash64;

use crate::grapheme::RowExtra;

/// Compact 32-bit packed terminal color: default, 256-indexed, or 24-bit RGB.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Color(pub u32);

impl Color {
  pub const DEFAULT: Self = Self(0);
  const KIND_INDEXED: u32 = 0x0100_0000;
  const KIND_RGB: u32 = 0x0200_0000;

  #[must_use]
  #[inline]
  pub const fn indexed(idx: u8) -> Self {
    Self(Self::KIND_INDEXED | idx as u32)
  }

  #[must_use]
  #[inline]
  pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
    Self(Self::KIND_RGB | ((r as u32) << 16) | ((g as u32) << 8) | b as u32)
  }

  #[must_use]
  #[inline]
  pub const fn is_default(self) -> bool {
    self.0 == 0
  }

  #[must_use]
  #[inline]
  pub const fn as_indexed(self) -> Option<u8> {
    if (self.0 & 0xFF00_0000) == Self::KIND_INDEXED {
      Some((self.0 & 0xFF) as u8)
    } else {
      None
    }
  }

  #[must_use]
  #[inline]
  pub const fn as_rgb(self) -> Option<(u8, u8, u8)> {
    if (self.0 & 0xFF00_0000) == Self::KIND_RGB {
      Some((
        ((self.0 >> 16) & 0xFF) as u8,
        ((self.0 >> 8) & 0xFF) as u8,
        (self.0 & 0xFF) as u8,
      ))
    } else {
      None
    }
  }
}

/// Cell style bitflags packed into `u16`.
///
/// Bits `0..=11` are rendition bits, `8` is the wide-glyph continuation marker, and the four high
/// bits carry the extra cell properties that used to live in dedicated fields.
pub mod attr {
  pub const NONE: u16 = 0;
  pub const BOLD: u16 = 1 << 0;
  pub const DIM: u16 = 1 << 1;
  pub const ITALIC: u16 = 1 << 2;
  pub const UNDERLINE: u16 = 1 << 3;
  pub const BLINK: u16 = 1 << 4;
  pub const REVERSE: u16 = 1 << 5;
  pub const HIDDEN: u16 = 1 << 6;
  pub const STRIKE: u16 = 1 << 7;
  /// Marks the trailing spacer cell of a 2-column wide glyph.
  pub const WIDE_CONT: u16 = 1 << 8;
  /// Bit offset for extended underline style (`CSI 4:Pm m`) in bits `9..=11`.
  pub const UL_STYLE_SHIFT: u16 = 9;
  pub const UL_STYLE_MASK: u16 = 0b111 << UL_STYLE_SHIFT;
  /// The head cell of a 2-column wide glyph.
  pub const WIDE: u16 = 1 << 12;
  /// The cell carries extra grapheme scalars in `Row::extra`.
  pub const HAS_GRAPHEME: u16 = 1 << 13;
  /// Reserved for OSC 8 hyperlinks.
  pub const HAS_HYPERLINK: u16 = 1 << 14;
  /// DEC protected cell (`DECSCA`).
  pub const PROTECTED: u16 = 1 << 15;

  pub const UL_NONE: u8 = 0;
  pub const UL_SINGLE: u8 = 1;
  pub const UL_DOUBLE: u8 = 2;
  pub const UL_CURLY: u8 = 3;
  pub const UL_DOTTED: u8 = 4;
  pub const UL_DASHED: u8 = 5;

  /// Extracts normalized underline style (`UL_NONE`..=`UL_DASHED`) from packed `attr`.
  #[must_use]
  #[inline]
  pub const fn underline_style(a: u16) -> u8 {
    if (a & UNDERLINE) == 0 {
      UL_NONE
    } else {
      let s = ((a & UL_STYLE_MASK) >> UL_STYLE_SHIFT) as u8;
      if s == 0 { UL_SINGLE } else { s }
    }
  }

  /// Packs an extended underline style (`0..=5`) into `attr` while keeping `UNDERLINE` compatible.
  #[must_use]
  #[inline]
  pub const fn set_underline_style(a: u16, style: u8) -> u16 {
    let base = a & !(UNDERLINE | UL_STYLE_MASK);
    match style {
      UL_NONE => base,
      UL_SINGLE => base | UNDERLINE,
      2..=5 => base | UNDERLINE | ((style as u16) << UL_STYLE_SHIFT),
      _ => base | UNDERLINE,
    }
  }
}

/// Cache-line-compact terminal cell (8 bytes, 8 cells per 64-byte cache line).
///
/// Colours live in the screen's [`StyleTable`](crate::style::StyleTable); the cell only carries
/// `style_id`. The glyph width is derived from the `WIDE`/`WIDE_CONT` attribute bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C, align(8))]
pub struct Cell {
  pub ch: char,
  pub attr: u16,
  pub style_id: u16,
}

const _: () = {
  assert!(size_of::<Cell>() == 8);
};

impl Default for Cell {
  #[inline]
  fn default() -> Self {
    Self::BLANK
  }
}

impl Cell {
  pub const BLANK: Self = Self {
    ch: ' ',
    attr: 0,
    style_id: 0,
  };

  #[must_use]
  #[inline]
  pub const fn new(ch: char, style_id: u16, attr: u16) -> Self {
    Self { ch, attr, style_id }
  }

  /// A single-column wide head cell.
  #[must_use]
  #[inline]
  pub const fn wide(ch: char, style_id: u16, attr: u16) -> Self {
    Self {
      ch,
      attr: (attr | attr::WIDE) & !attr::WIDE_CONT,
      style_id,
    }
  }

  /// The spacer cell trailing a wide head.
  #[must_use]
  #[inline]
  pub const fn wide_cont(style_id: u16, attr: u16) -> Self {
    Self {
      ch: ' ',
      attr: (attr & !(attr::WIDE | attr::HAS_GRAPHEME)) | attr::WIDE_CONT,
      style_id,
    }
  }

  #[must_use]
  #[inline]
  pub const fn blank_with(style_id: u16, attr: u16) -> Self {
    Self {
      ch: ' ',
      attr: attr & !(attr::WIDE_CONT | attr::WIDE | attr::HAS_GRAPHEME),
      style_id,
    }
  }

  /// Display width in columns: `0` for a wide continuation, `2` for a wide head, else `1`.
  #[must_use]
  #[inline]
  pub const fn width(&self) -> u8 {
    if (self.attr & attr::WIDE_CONT) != 0 {
      0
    } else if (self.attr & attr::WIDE) != 0 {
      2
    } else {
      1
    }
  }

  /// Whether the cell is the default blank cell (space, default style, no attribute bits).
  #[must_use]
  #[inline]
  pub const fn is_blank(&self) -> bool {
    self.ch == ' ' && self.style_id == 0 && self.attr == 0
  }

  #[must_use]
  #[inline]
  pub const fn is_wide_cont(&self) -> bool {
    (self.attr & attr::WIDE_CONT) != 0
  }

  #[must_use]
  #[inline]
  pub const fn is_wide(&self) -> bool {
    (self.attr & attr::WIDE) != 0
  }

  #[must_use]
  #[inline]
  pub const fn has_grapheme(&self) -> bool {
    (self.attr & attr::HAS_GRAPHEME) != 0
  }
}

/// One terminal row carrying an occupied-column watermark (`occ`), generation stamp,
/// and lazily memoized 64-bit content fingerprint for COW sharing and O(R) scroll diffing.
#[derive(Clone, Debug)]
pub struct Row {
  pub cell_li: Vec<Cell>,
  pub rev: u64,
  pub wrapped: bool,
  pub occ: u16,
  /// Sparse grapheme clusters; `None` for pure single-scalar rows (the common case).
  pub extra: Option<Box<RowExtra>>,
  fp_cache: StdCell<u64>,
}

impl PartialEq for Row {
  #[inline]
  fn eq(&self, other: &Self) -> bool {
    self.cell_li.len() == other.cell_li.len()
      && self.wrapped == other.wrapped
      && self.occ == other.occ
      && match (&self.extra, &other.extra) {
        (None, None) => true,
        (Some(a), Some(b)) => a == b,
        // An empty cluster map is equivalent to no map at all.
        (None, Some(b)) => b.is_empty(),
        (Some(a), None) => a.is_empty(),
      }
      && self.cell_li[..usize::from(self.occ)] == other.cell_li[..usize::from(other.occ)]
  }
}

impl Eq for Row {}

impl Row {
  #[must_use]
  pub fn blank(cols: u16, rev: u64) -> Self {
    Self {
      cell_li: vec![Cell::BLANK; usize::from(cols)],
      rev,
      wrapped: false,
      occ: 0,
      extra: None,
      fp_cache: StdCell::new(0),
    }
  }

  #[must_use]
  pub fn filled(cols: u16, fill: Cell, rev: u64) -> Self {
    if fill.is_blank() {
      return Self::blank(cols, rev);
    }
    Self {
      cell_li: vec![fill; usize::from(cols)],
      rev,
      wrapped: false,
      occ: cols,
      extra: None,
      fp_cache: StdCell::new(0),
    }
  }

  #[must_use]
  #[inline]
  pub const fn is_blank_row(&self) -> bool {
    !self.wrapped && self.occ == 0
  }

  /// Whether the row carries grapheme clusters or hyperlinks in `extra`.
  #[must_use]
  #[inline]
  pub fn has_extra(&self) -> bool {
    self.extra.as_ref().is_some_and(|e| !e.is_empty())
  }

  #[must_use]
  #[inline]
  pub fn gr_at(&self, col: u16) -> Option<&str> {
    self.extra.as_ref().and_then(|e| e.get(col))
  }

  /// Lazily allocates the sparse extra map.
  pub fn extra_mut(&mut self) -> &mut RowExtra {
    self.extra.get_or_insert_with(Default::default)
  }

  /// Appends a trailing scalar to the cluster at `col`.
  pub fn push_gr(&mut self, col: u16, ch: char) {
    if let Some(cell) = self.cell_li.get_mut(usize::from(col)) {
      cell.attr |= attr::HAS_GRAPHEME;
      self.extra_mut().push(col, ch);
    }
  }

  /// Drops the cluster at `col` and clears the cell's grapheme bit.
  pub fn clear_gr(&mut self, col: u16) {
    let Some(extra) = self.extra.as_mut() else {
      return;
    };
    extra.clear(col);
    if extra.is_empty() {
      self.extra = None;
    }
    if let Some(cell) = self.cell_li.get_mut(usize::from(col)) {
      cell.attr &= !attr::HAS_GRAPHEME;
    }
  }

  #[inline]
  pub fn invalidate_fp(&mut self) {
    self.fp_cache.set(0);
  }

  #[inline]
  pub fn mark_dirty(&mut self, rev: u64) {
    self.rev = rev;
    self.invalidate_fp();
  }

  /// Trims trailing default blank cells off the `occ` watermark in O(delta).
  #[inline]
  pub fn trim_occ(&mut self) {
    let mut occ = usize::from(self.occ).min(self.cell_li.len());
    while occ > 0 && self.cell_li[occ - 1].is_blank() {
      occ -= 1;
    }
    self.occ = occ as u16;
  }

  /// Recomputes `occ` from the full row length and invalidates the fingerprint cache.
  #[inline]
  pub fn recompute_occ(&mut self) {
    self.occ = self.cell_li.len() as u16;
    self.trim_occ();
    self.invalidate_fp();
  }

  /// Writes a wide head cell at `col` plus its continuation cell at `col + 1`.
  ///
  /// One occupancy update and one fingerprint invalidation instead of two, which is the hot path
  /// for CJK text. Callers must guarantee `col + 1` is inside the row, as `set_cell` does.
  #[inline]
  pub fn set_wide_pair(&mut self, col: usize, head: Cell, cont: Cell) {
    debug_assert!(col + 1 < self.cell_li.len(), "wide pair must fit the row");
    self.cell_li[col] = head;
    self.cell_li[col + 1] = cont;
    self.occ = self.occ.max((col + 2) as u16);
    self.clear_gr(col as u16);
    self.clear_gr((col + 1) as u16);
    self.invalidate_fp();
  }

  #[inline]
  pub fn set_cell(&mut self, col: usize, cell: Cell) {
    self.cell_li[col] = cell;
    if !cell.is_blank() {
      self.occ = self.occ.max((col + 1) as u16);
    } else if col + 1 == usize::from(self.occ) {
      self.trim_occ();
    }
    self.clear_gr(col as u16);
    self.invalidate_fp();
  }

  pub fn clear_gr_range(&mut self, start: usize, end: usize) {
    if self.extra.is_none() {
      return;
    }
    let len = self.cell_li.len();
    let lo = start.min(len);
    let hi = end.min(len);
    for cell in &mut self.cell_li[lo..hi] {
      cell.attr &= !attr::HAS_GRAPHEME;
    }
    if let Some(extra) = self.extra.as_mut() {
      extra.clear_range(lo, hi);
      if extra.is_empty() {
        self.extra = None;
      }
    }
  }

  pub fn reset(&mut self, fill: Cell, rev: u64) {
    if fill.is_blank() {
      let clear_end = usize::from(self.occ).min(self.cell_li.len());
      self.cell_li[..clear_end].fill(Cell::BLANK);
      self.occ = 0;
    } else {
      self.cell_li.fill(fill);
      self.occ = self.cell_li.len() as u16;
    }
    self.wrapped = false;
    self.extra = None;
    self.mark_dirty(rev);
  }

  pub fn resize(&mut self, cols: u16, rev: u64) {
    let target = usize::from(cols);
    if self.cell_li.len() != target {
      self.cell_li.resize(target, Cell::BLANK);
      self.occ = self.occ.min(cols);
      self.repair_wide_pair(Cell::BLANK);
      self.trim_occ();
      if let Some(extra) = self.extra.as_mut() {
        extra.truncate(cols);
        if extra.is_empty() {
          self.extra = None;
        }
      }
      self.mark_dirty(rev);
    }
  }

  /// Replaces any half of a wide character left without its partner by `blank`.
  ///
  /// Erasing, deleting, inserting or resizing can split a wide glyph from its continuation cell;
  /// a lone half renders as a full-width glyph overlapping its neighbour, which is the classic
  /// "half character" smear. Repair is O(cols) and only runs after boundary edits.
  pub fn repair_wide_pair(&mut self, blank: Cell) {
    let occupied = usize::from(self.occ).min(self.cell_li.len());
    // Wide glyphs are rare in the rows that go through boundary edits (status lines, prompts), so
    // the scan is skipped entirely instead of costing O(cols) per erase.
    if !self.cell_li[..occupied]
      .iter()
      .any(|c| c.width() == 2 || c.is_wide_cont())
    {
      return;
    }
    let cols = self.cell_li.len();
    let mut c = 0usize;
    while c < cols {
      let cell = self.cell_li[c];
      if cell.is_wide_cont() {
        if c == 0 || self.cell_li[c - 1].width() != 2 {
          self.cell_li[c] = blank;
          self.clear_gr(c as u16);
        }
        c += 1;
      } else if cell.width() == 2 {
        if c + 1 >= cols || !self.cell_li[c + 1].is_wide_cont() {
          self.cell_li[c] = blank;
          self.clear_gr(c as u16);
          // Only this cell is repaired; the next one may be a fresh lead that needs its own check.
          c += 1;
        } else {
          c += 2;
        }
      } else {
        c += 1;
      }
    }
  }

  /// Lazily computes and caches a 64-bit content fingerprint over `cell_li[..occ]`.
  #[must_use]
  pub fn fingerprint(&self) -> u64 {
    let cached = self.fp_cache.get();
    if cached != 0 {
      return cached;
    }
    let occ = usize::from(self.occ).min(self.cell_li.len());
    let fp = if occ == 0 && !self.wrapped && !self.has_extra() {
      0
    } else {
      let slice = &self.cell_li[..occ];
      // SAFETY: `Cell` is `#[repr(C)]`, `size_of::<Cell>() == 8`, and all fields are initialized
      // with no padding holes.
      let raw =
        unsafe { slice::from_raw_parts(slice.as_ptr().cast::<u8>(), occ * size_of::<Cell>()) };
      let mut fp = hash64(raw)
        ^ (u64::from(self.wrapped) << 63)
        ^ u64::from(self.occ).wrapping_mul(0x9E37_79B9_7F4A_7C15);
      if let Some(extra) = &self.extra {
        // Fold in an order-independent way: `gr_map` iteration order depends
        // on the hash table's insertion history, not on row content.
        let mut extra_fp = 0u64;
        for (&col, text) in &extra.gr_map {
          extra_fp ^= hash64(text.as_bytes())
            .wrapping_add(u64::from(col).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        }
        fp ^= extra_fp;
      }
      // A zero fingerprint would alias the "not cached" sentinel.
      if fp == 0 { 1 } else { fp }
    };
    self.fp_cache.set(fp);
    fp
  }
}

/// Per-thread memo of the last requested `(cols, row)` blank row.
type BlankRowCache = RefCell<Option<(u16, Rc<Row>)>>;

thread_local! {
  static BLANK_ROW_CACHE: BlankRowCache = const { RefCell::new(None) };
}

/// Returns a globally shared copy-on-write blank [`Row`] for width `cols`.
#[must_use]
pub fn shared_blank_row(cols: u16) -> Rc<Row> {
  BLANK_ROW_CACHE.with(|cache| {
    let mut slot = cache.borrow_mut();
    if let Some((cached_cols, ref row)) = *slot
      && cached_cols == cols
    {
      return Rc::clone(row);
    }
    let fresh = Rc::new(Row::blank(cols, 0));
    *slot = Some((cols, Rc::clone(&fresh)));
    fresh
  })
}
