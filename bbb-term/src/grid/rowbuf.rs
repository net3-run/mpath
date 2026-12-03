use std::rc::Rc;

use crate::cell::{Cell, Row, shared_blank_row};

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
  pub(super) fn fill_row_rc(cols: u16, fill: Cell, rev: u64) -> Rc<Row> {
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

  #[expect(
    clippy::too_many_arguments,
    reason = "flat region arguments keep the hot scroll path allocation-free"
  )]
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
    if top > bottom || bottom >= n || shift == 0 {
      return;
    }
    let shift = shift.min(bottom - top + 1);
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

  #[expect(
    clippy::too_many_arguments,
    reason = "flat region arguments keep the hot scroll path allocation-free"
  )]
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
    if top > bottom || bottom >= n || shift == 0 {
      return;
    }
    let shift = shift.min(bottom - top + 1);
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
        if slot.is_blank_row() {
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
      let top_drop =
        excess.min(usize::from(*cursor_row).saturating_sub(usize::from(rows.saturating_sub(1))));
      if top_drop > 0 {
        self.row_li.drain(0..top_drop);
        *cursor_row = cursor_row.saturating_sub(top_drop as u16);
      }
      self.row_li.truncate(target_rows);
    }
  }
}
