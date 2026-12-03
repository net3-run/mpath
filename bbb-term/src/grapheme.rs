//! Extended-grapheme-cluster attachment rules and the sparse per-row cluster map.
//!
//! The emulator only needs the subset of UAX #29 that changes what a terminal cell displays:
//! combining marks, variation selectors, emoji modifiers, ZWJ sequences, tag sequences and
//! regional-indicator pairs. A cluster is stored as the extra scalars appended to the base cell.

use ihash::{HashMap, HashMapExt};
use unicode_width::UnicodeWidthChar;

/// Hard cap on scalars in one cell cluster (base included) to bound memory under hostile input.
pub const MAX_CLUSTER_SCALAR: usize = 16;

const ZWJ: char = '\u{200D}';
const VS15: char = '\u{FE0E}';
const VS16: char = '\u{FE0F}';

/// Whether `ch` extends the cluster made of base scalar `base` plus `extra` trailing scalars.
#[must_use]
pub fn is_cluster_extend_parts(ch: char, base: char, extra: &str) -> bool {
  // Anything after a ZWJ continues the emoji sequence, whatever its own class is.
  if extra.ends_with(ZWJ) {
    return true;
  }
  match ch {
    ZWJ | VS15 | VS16 => true,
    // Emoji modifiers (skin tones) and tag characters used by subdivision flags.
    '\u{1F3FB}'..='\u{1F3FF}' | '\u{E0020}'..='\u{E007F}' => true,
    // Regional indicators pair up: the second one joins, then a following one starts a new flag.
    '\u{1F1E6}'..='\u{1F1FF}' => regional_indicator_odd(base, extra),
    // Combining marks and other zero-width scalars.
    _ => matches!(ch.width(), Some(0)),
  }
}

/// Cheap pre-filter: could `ch` possibly extend a cluster?
///
/// The bulk write path calls this for every non-ASCII scalar, so it must not touch the
/// `unicode-width` tables for the CJK ideographs that dominate real traffic.
#[must_use]
pub fn is_extend_candidate(ch: char) -> bool {
  match ch {
    ZWJ | VS15 | VS16 => true,
    '\u{1F3FB}'..='\u{1F3FF}' | '\u{E0020}'..='\u{E007F}' | '\u{1F1E6}'..='\u{1F1FF}' => true,
    // Combining marks in the blocks terminals actually receive.
    '\u{0300}'..='\u{036F}'
    | '\u{0483}'..='\u{0489}'
    | '\u{0591}'..='\u{05BD}'
    | '\u{0610}'..='\u{061A}'
    | '\u{064B}'..='\u{065F}'
    | '\u{0670}'
    | '\u{06D6}'..='\u{06DC}'
    | '\u{0711}'
    | '\u{0730}'..='\u{074A}'
    | '\u{07A6}'..='\u{07B0}'
    | '\u{0E31}'
    | '\u{0E34}'..='\u{0E3A}'
    | '\u{0E47}'..='\u{0E4E}'
    | '\u{1AB0}'..='\u{1AFF}'
    | '\u{1DC0}'..='\u{1DFF}'
    | '\u{20D0}'..='\u{20FF}'
    | '\u{FE00}'..='\u{FE0F}'
    | '\u{FE20}'..='\u{FE2F}' => true,
    _ => false,
  }
}

fn regional_indicator_odd(base: char, extra: &str) -> bool {
  let mut ri_cnt = usize::from(matches!(base, '\u{1F1E6}'..='\u{1F1FF}'));
  for c in extra.chars() {
    if matches!(c, '\u{1F1E6}'..='\u{1F1FF}') {
      ri_cnt += 1;
    }
  }
  // Only a flag base pairs with the next regional indicator.
  ri_cnt % 2 == 1
}

/// Whether appending `ch` upgrades a narrow base to a two-column cell (`U+FE0F` emoji presentation).
#[must_use]
pub fn upgrades_width(ch: char, base: char) -> bool {
  ch == VS16 && base.width() == Some(1)
}

/// Sparse per-row grapheme clusters keyed by the head cell column.
///
/// Rows without clusters keep `Row::extra == None`, so plain ASCII text pays neither a byte nor a
/// lookup.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RowExtra {
  pub gr_map: HashMap<u16, Box<str>>,
}

impl RowExtra {
  #[must_use]
  #[inline]
  pub fn is_empty(&self) -> bool {
    self.gr_map.is_empty()
  }

  #[must_use]
  #[inline]
  pub fn get(&self, col: u16) -> Option<&str> {
    self.gr_map.get(&col).map(Box::as_ref)
  }

  /// Appends `ch` to the cluster at `col`, ignoring scalars past [`MAX_CLUSTER_SCALAR`].
  pub fn push(&mut self, col: u16, ch: char) {
    let entry = self.gr_map.entry(col).or_insert_with(|| Box::from(""));
    let scalar_cnt = entry.chars().count() + 1;
    if scalar_cnt >= MAX_CLUSTER_SCALAR {
      return;
    }
    let mut next = entry.to_string();
    next.push(ch);
    *entry = next.into_boxed_str();
  }

  pub fn clear(&mut self, col: u16) {
    self.gr_map.remove(&col);
  }

  /// Removes every cluster whose head column is in `start..end`.
  pub fn clear_range(&mut self, start: usize, end: usize) {
    if self.gr_map.is_empty() {
      return;
    }
    let lo = start as u16;
    let hi = end.min(usize::from(u16::MAX)) as u16;
    self.gr_map.retain(|&col, _| col < lo || col >= hi);
  }

  /// Removes every cluster at or right of `cols`.
  pub fn truncate(&mut self, cols: u16) {
    if self.gr_map.is_empty() {
      return;
    }
    self.gr_map.retain(|&col, _| col < cols);
  }

  /// Shifts clusters left by `cnt` for heads at/after `from`, dropping heads inside the cut.
  pub fn shift_left(&mut self, from: u16, cnt: u16) {
    if self.gr_map.is_empty() {
      return;
    }
    let mut next = HashMap::with_capacity(self.gr_map.len());
    for (&col, text) in &self.gr_map {
      if col < from {
        next.insert(col, text.clone());
      } else if let Some(dst) = col.checked_sub(cnt)
        && dst >= from
      {
        next.insert(dst, text.clone());
      }
    }
    self.gr_map = next;
  }

  /// Shifts clusters right by `cnt` for heads at/after `from`, dropping heads pushed off `cols`.
  pub fn shift_right(&mut self, from: u16, cnt: u16, cols: u16) {
    if self.gr_map.is_empty() {
      return;
    }
    let mut next = HashMap::with_capacity(self.gr_map.len());
    for (&col, text) in &self.gr_map {
      if col < from {
        next.insert(col, text.clone());
      } else {
        let dst = col.saturating_add(cnt);
        if dst < cols {
          next.insert(dst, text.clone());
        }
      }
    }
    self.gr_map = next;
  }
}
