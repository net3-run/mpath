use super::Screen;

/// Default horizontal tab stops: every 8 columns, excluding column 0.
pub(super) fn default_tab_stop_li(cols: u16) -> Vec<u16> {
  (1..=usize::from(cols) / 8)
    .map(|i| (i * 8) as u16)
    .filter(|&c| c < cols)
    .collect()
}

impl Screen {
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
}
