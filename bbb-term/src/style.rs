//! Per-screen interned rendition table shared by the 8-byte [`Cell`](crate::cell::Cell)s.
//!
//! A cell only carries a 16-bit style id; the full colours live here so a 200x60 screen costs
//! 96 KiB instead of 192 KiB and the diff/ANSI writers resolve each distinct style once.

use ihash::{HashMap, HashMapExt};

/// Id of the default rendition (`fg`/`bg`/underline colour all default).
pub const STYLE_DEFAULT: u16 = 0;

/// Interning cap: ids are `u16`, so the table stops growing before the id space wraps.
const STYLE_MAX: usize = 1 << 16;

/// Fully resolved rendition of one cell (colours only; the attribute bits stay in the cell).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Style {
  pub fg: u32,
  pub bg: u32,
  pub ul: u32,
}

impl Style {
  pub const DEFAULT: Self = Self {
    fg: 0,
    bg: 0,
    ul: 0,
  };

  #[must_use]
  #[inline]
  pub const fn is_default(self) -> bool {
    self.fg == 0 && self.bg == 0 && self.ul == 0
  }
}

/// Interned rendition table; style ids are only meaningful inside the owning [`Screen`].
///
/// [`Screen`]: crate::grid::Screen
#[derive(Clone, Debug)]
pub struct StyleTable {
  style_li: Vec<Style>,
  id_map: HashMap<Style, u16>,
  /// Single-entry memo for the rendition the writer is currently painting with.
  ///
  /// Every printable run and every erased row asks for the same rendition, so the common case
  /// must not pay a hash lookup. The sentinel triple can never be a real color.
  last: (Style, u16),
}

impl Default for StyleTable {
  fn default() -> Self {
    Self::new()
  }
}

impl PartialEq for StyleTable {
  fn eq(&self, other: &Self) -> bool {
    self.style_li == other.style_li
  }
}

impl Eq for StyleTable {}

impl StyleTable {
  #[must_use]
  pub fn new() -> Self {
    let mut id_map = HashMap::new();
    id_map.insert(Style::DEFAULT, STYLE_DEFAULT);
    Self {
      style_li: vec![Style::DEFAULT],
      id_map,
      last: (
        Style {
          fg: u32::MAX,
          bg: u32::MAX,
          ul: u32::MAX,
        },
        STYLE_DEFAULT,
      ),
    }
  }

  /// Resolves `id`, falling back to the default style for ids never handed out by this table.
  #[must_use]
  #[inline]
  pub fn get(&self, id: u16) -> Style {
    self
      .style_li
      .get(usize::from(id))
      .copied()
      .unwrap_or(Style::DEFAULT)
  }

  /// Returns the id already interned for `style`, if any.
  ///
  /// Read-only callers (the predictor inheriting the cursor rendition) cannot intern without a
  /// mutable screen, so they fall back to the default rendition when the style is unseen.
  #[must_use]
  #[inline]
  pub fn find(&self, style: Style) -> Option<u16> {
    self.id_map.get(&style).copied()
  }

  /// Interns `style`, returning its stable id for this screen.
  #[must_use]
  pub fn intern(&mut self, style: Style) -> u16 {
    // The default rendition is id 0 by construction; after `SGR 0` it is requested once per run,
    // so answer it without touching the memo or the hash map.
    if style.is_default() {
      return STYLE_DEFAULT;
    }
    let (last, last_id) = self.last;
    if style == last {
      return last_id;
    }
    let id = self.intern_slow(style);
    self.last = (style, id);
    id
  }

  fn intern_slow(&mut self, style: Style) -> u16 {
    if let Some(&id) = self.id_map.get(&style) {
      return id;
    }
    if self.style_li.len() >= STYLE_MAX {
      // Degrade to the default rendition rather than corrupting the id space.
      return STYLE_DEFAULT;
    }
    let id = self.style_li.len() as u16;
    self.style_li.push(style);
    self.id_map.insert(style, id);
    id
  }

  /// Interns a foreground/background pair with no underline colour.
  #[must_use]
  #[inline]
  pub fn intern_fg_bg(&mut self, fg: u32, bg: u32) -> u16 {
    self.intern(Style { fg, bg, ul: 0 })
  }

  #[must_use]
  #[inline]
  pub fn len(&self) -> usize {
    self.style_li.len()
  }

  #[must_use]
  #[inline]
  pub fn is_empty(&self) -> bool {
    self.style_li.len() <= 1
  }

  /// Returns whether every `style_id` valid in `self` maps to the exact same `Style` in `other`.
  #[must_use]
  #[inline]
  pub fn is_prefix_of(&self, other: &Self) -> bool {
    self.style_li.len() <= other.style_li.len()
      && self.style_li.as_slice() == &other.style_li[..self.style_li.len()]
  }
}
