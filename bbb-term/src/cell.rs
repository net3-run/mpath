use std::{
  cell::{Cell as StdCell, RefCell},
  mem::size_of,
  rc::Rc,
  slice,
};

use ihash::hash64;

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

/// Cache-line-compact terminal cell (16 bytes, 4 cells per 64-byte cache line).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct Cell {
  pub fg: u32,
  pub bg: u32,
  pub ch: char,
  pub attr: u16,
  pub width: u8,
  pub pad: u8,
}

const _: () = {
  assert!(size_of::<Cell>() == 16);
};

impl Default for Cell {
  #[inline]
  fn default() -> Self {
    Self::BLANK
  }
}

impl Cell {
  pub const BLANK: Self = Self {
    fg: 0,
    bg: 0,
    ch: ' ',
    attr: 0,
    width: 1,
    pad: 0,
  };

  #[must_use]
  #[inline]
  pub const fn new(ch: char, fg: u32, bg: u32, attr: u16, width: u8) -> Self {
    Self {
      fg,
      bg,
      ch,
      attr,
      width,
      pad: 0,
    }
  }

  #[must_use]
  #[inline]
  pub const fn blank_with(fg: u32, bg: u32, attr: u16) -> Self {
    Self {
      fg,
      bg,
      ch: ' ',
      attr: attr & !attr::WIDE_CONT,
      width: 1,
      pad: 0,
    }
  }

  #[must_use]
  #[inline]
  pub const fn is_blank(&self) -> bool {
    self.ch == ' ' && self.fg == 0 && self.bg == 0 && self.attr == 0
  }

  #[must_use]
  #[inline]
  pub const fn is_wide_cont(&self) -> bool {
    (self.attr & attr::WIDE_CONT) != 0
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
  fp_cache: StdCell<(u64, bool)>,
}

impl PartialEq for Row {
  #[inline]
  fn eq(&self, other: &Self) -> bool {
    self.cell_li.len() == other.cell_li.len()
      && self.wrapped == other.wrapped
      && self.occ == other.occ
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
      fp_cache: StdCell::new((0, false)),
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
      fp_cache: StdCell::new((0, false)),
    }
  }

  #[must_use]
  #[inline]
  pub const fn is_blank_cells(&self) -> bool {
    !self.wrapped && self.occ == 0
  }

  #[inline]
  pub fn invalidate_fp(&mut self) {
    self.fp_cache.set((0, false));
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
    self.invalidate_fp();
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
    self.mark_dirty(rev);
  }

  pub fn resize(&mut self, cols: u16, rev: u64) {
    let target = usize::from(cols);
    if self.cell_li.len() != target {
      self.cell_li.resize(target, Cell::BLANK);
      self.occ = self.occ.min(cols);
      self.repair_wide_pair(Cell::BLANK);
      self.trim_occ();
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
      .any(|c| c.width == 2 || c.is_wide_cont())
    {
      return;
    }
    let cols = self.cell_li.len();
    let mut c = 0usize;
    while c < cols {
      let cell = self.cell_li[c];
      if cell.is_wide_cont() {
        if c == 0 || self.cell_li[c - 1].width != 2 {
          self.cell_li[c] = blank;
        }
        c += 1;
      } else if cell.width == 2 {
        if c + 1 >= cols || !self.cell_li[c + 1].is_wide_cont() {
          self.cell_li[c] = blank;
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
    let (cached, valid) = self.fp_cache.get();
    if valid {
      return cached;
    }
    let occ = usize::from(self.occ).min(self.cell_li.len());
    let fp = if occ == 0 && !self.wrapped {
      0
    } else {
      let slice = &self.cell_li[..occ];
      // SAFETY: `Cell` is `#[repr(C)]` with `size_of::<Cell>() == 16` and no padding holes.
      let raw =
        unsafe { slice::from_raw_parts(slice.as_ptr().cast::<u8>(), occ * size_of::<Cell>()) };
      hash64(raw)
        ^ (u64::from(self.wrapped) << 63)
        ^ u64::from(self.occ).wrapping_mul(0x9E37_79B9_7F4A_7C15)
    };
    self.fp_cache.set((fp, true));
    fp
  }
}

thread_local! {
  static BLANK_ROW_CACHE: RefCell<Option<(u16, Rc<Row>)>> = const { RefCell::new(None) };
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
