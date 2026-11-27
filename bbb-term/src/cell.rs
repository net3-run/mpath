use std::mem::size_of;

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

/// One terminal row carrying a generation stamp for O(1) diff skipping.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
  pub cell_li: Vec<Cell>,
  pub rev: u64,
  pub wrapped: bool,
}

impl Row {
  #[must_use]
  pub fn blank(cols: u16, rev: u64) -> Self {
    Self {
      cell_li: vec![Cell::BLANK; usize::from(cols)],
      rev,
      wrapped: false,
    }
  }

  pub fn reset(&mut self, fill: Cell, rev: u64) {
    self.cell_li.fill(fill);
    self.wrapped = false;
    self.rev = rev;
  }

  pub fn resize(&mut self, cols: u16, rev: u64) {
    let target = usize::from(cols);
    if self.cell_li.len() != target {
      self.cell_li.resize(target, Cell::BLANK);
      self.rev = rev;
    }
  }
}
