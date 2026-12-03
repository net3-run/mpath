use std::time::Instant;

use crate::{cell::attr, style::STYLE_DEFAULT};

/// Bits owned by wide-cell pairing and grapheme storage, never by an SGR rendition.
pub(super) const RENDITION_MASK: u16 = attr::WIDE | attr::WIDE_CONT | attr::HAS_GRAPHEME;

/// One predicted cell together with the host cell it replaced.
///
/// The rendition is captured at prediction time from the cell to the left, matching Mosh's
/// left-cell heuristic, so a character typed into a coloured prompt appears in the prompt's
/// colour instead of the destination cell's stale one.
#[derive(Clone, Debug)]
pub(super) struct PredictedCell {
  pub(super) row: u16,
  pub(super) col: u16,
  pub(super) ch: char,
  pub(super) orig_ch: char,
  pub(super) width: u8,
  pub(super) style_id: u16,
  pub(super) attr: u16,
  pub(super) expire_seq: u64,
  pub(super) epoch: u64,
  pub(super) created_at: Instant,
  /// `true` when the prediction only erases the cell (backspace, shifted-out content).
  pub(super) blank: bool,
}

#[derive(Clone, Debug)]
pub(super) struct PredictedCursor {
  pub(super) row: u16,
  pub(super) col: u16,
  pub(super) wrap_pending: bool,
  pub(super) expire_seq: u64,
  pub(super) epoch: u64,
  pub(super) created_at: Instant,
}

/// Effective content of one column: a queued prediction wins over the host base cell.
#[derive(Clone, Copy)]
pub(super) struct EffCell {
  pub(super) ch: char,
  pub(super) width: u8,
  pub(super) style_id: u16,
  pub(super) attr: u16,
  pub(super) has_gr: bool,
}

impl EffCell {
  pub(super) const BLANK: Self = Self {
    ch: ' ',
    width: 1,
    style_id: STYLE_DEFAULT,
    attr: 0,
    has_gr: false,
  };
}
