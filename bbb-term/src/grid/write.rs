use super::{Screen, is_wide_ideograph, term_mode, width_bucket};
use crate::{
  cell::{Cell, attr},
  grapheme::{is_cluster_extend_parts, is_extend_candidate, upgrades_width},
  style::STYLE_DEFAULT,
};

impl Screen {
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
      } else {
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
    // CJK logs start with an ideograph run often enough that the extra branch is
    // free: the fast path consumes the longest prefix of double-width glyphs and
    // hands any mixed tail back to the generic scalar loop.
    let mut rest = text;
    if !insert_mode
      && !self.cursor.wrap_pending
      && self.last_ch != '\u{200D}'
      && cols >= 2
      && usize::from(self.cursor.col) + 1 < cols
      && rest.chars().next().is_some_and(is_wide_ideograph)
    {
      rest = self.put_wide_ideograph_run(rest, cols, autowrap, sid, cur_attr);
      if rest.is_empty() {
        return;
      }
    }
    self.put_utf8_generic_run(rest, cols, autowrap, sid, cur_attr, insert_mode);
  }

  /// Generic scalar loop for text that is not a pure ideograph prefix.
  #[expect(
    clippy::too_many_arguments,
    reason = "the write state is already threaded through the caller's flat arguments"
  )]
  fn put_utf8_generic_run(
    &mut self,
    text: &str,
    cols: usize,
    autowrap: bool,
    sid: u16,
    cur_attr: u16,
    insert_mode: bool,
  ) {
    // Preserve ZWJ state across chunk boundaries when preceded immediately by U+200D.
    let mut after_zwj = self.last_ch == '\u{200D}';
    let mut char_iter = text.chars().peekable();

    while let Some(ch) = char_iter.next() {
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
        // Direct cell writes: `set_cell`/`set_wide_pair` clear graphemes and invalidate the row
        // fingerprint per scalar. A plain text run touches neither `extra` nor `rev` per cell, so
        // one `mark_dirty` at the end covers the whole row segment.
        let has_extra = row.extra.is_some();
        let mut occ = usize::from(row.occ);
        loop {
          // Overwriting one half of a wide glyph must clear the other half.
          let target = row.cell_li[col];
          if target.is_wide_cont() {
            if col > 0 {
              row.cell_li[col - 1] = Cell::BLANK;
              if has_extra {
                row.clear_gr((col - 1) as u16);
              }
            }
          } else if target.width() == 2 && col + 1 < cols {
            row.cell_li[col + 1] = Cell::BLANK;
            if has_extra {
              row.clear_gr((col + 1) as u16);
            }
          }

          if w == 2 && col + 1 < cols {
            if row.cell_li[col + 1].width() == 2 && col + 2 < cols {
              row.cell_li[col + 2] = Cell::BLANK;
              if has_extra {
                row.clear_gr((col + 2) as u16);
              }
            }
            row.cell_li[col] = Cell::wide(cur, sid, cur_attr);
            row.cell_li[col + 1] = Cell::wide_cont(sid, cur_attr);
            if has_extra {
              row.clear_gr(col as u16);
              row.clear_gr((col + 1) as u16);
            }
            occ = occ.max(col + 2);
            col += 2;
          } else {
            let cell = Cell::new(cur, sid, cur_attr);
            row.cell_li[col] = cell;
            if !cell.is_blank() {
              occ = occ.max(col + 1);
            }
            if has_extra {
              row.clear_gr(col as u16);
            }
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
          let Some(&next) = char_iter.peek() else {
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
          let _ = char_iter.next();
          cur = next;
          w = next_w;
        }
        row.occ = occ as u16;
        // A blank tail, or a cleared wide partner, can leave `occ` past the last visible cell.
        // Per-cell `set_cell` trimmed eagerly; do the equivalent once for the whole run.
        row.trim_occ();
        row.mark_dirty(rev);
      }
      self.cursor.col = col as u16;
      self.cursor.wrap_pending = wrap_pending;
      self.last_ch = cur;
    }
  }

  /// Writes the ideograph prefix of `text`, taking one row borrow per visual row.
  ///
  /// Returns the unconsumed tail, which starts at the first non-ideograph scalar
  /// or at an ideograph the current row cannot fit. The caller feeds that tail
  /// to [`Self::put_utf8_generic_run`] so cluster and ASCII handling stay in one
  /// place. Autowrap mirrors the generic path: a full row records a pending wrap,
  /// and only an ideograph that actually follows on the next row commits it.
  fn put_wide_ideograph_run<'a>(
    &mut self,
    text: &'a str,
    cols: usize,
    autowrap: bool,
    sid: u16,
    cur_attr: u16,
  ) -> &'a str {
    let mut char_iter = text.char_indices();
    let mut stop_off = None;
    loop {
      let row_idx = usize::from(self.cursor.row);
      let rev = self.next_gen();
      let mut col = usize::from(self.cursor.col);
      let mut last = None;
      let full;
      {
        let row = self.row_mut(row_idx);
        let has_extra = row.extra.is_some();
        let mut occ = usize::from(row.occ);
        while col + 1 < cols {
          let Some((off, ch)) = char_iter.next() else {
            break;
          };
          if !is_wide_ideograph(ch) {
            // Re-expose the scalar to the caller; `next` already consumed it.
            stop_off = Some(off);
            break;
          }
          // Overwriting one half of a wide glyph must clear the other half.
          if row.cell_li[col].is_wide_cont() && col > 0 {
            row.cell_li[col - 1] = Cell::BLANK;
            if has_extra {
              row.clear_gr((col - 1) as u16);
            }
          }
          if row.cell_li[col + 1].width() == 2 && col + 2 < cols {
            row.cell_li[col + 2] = Cell::BLANK;
            if has_extra {
              row.clear_gr((col + 2) as u16);
            }
          }
          row.cell_li[col] = Cell::wide(ch, sid, cur_attr);
          row.cell_li[col + 1] = Cell::wide_cont(sid, cur_attr);
          if has_extra {
            row.clear_gr(col as u16);
            row.clear_gr((col + 1) as u16);
          }
          occ = occ.max(col + 2);
          col += 2;
          last = Some(ch);
        }
        // Only a pair that ended at the last column is a true pending wrap. With
        // one column left the next glyph may still be narrow, exactly like the
        // generic loop, so `wrap_pending` must stay clear.
        full = col >= cols;
        if full {
          // Park on the last column like the generic path.
          col = cols - 1;
        }
        row.occ = occ as u16;
        row.trim_occ();
        row.mark_dirty(rev);
      }
      if let Some(ch) = last {
        self.last_ch = ch;
      }
      self.cursor.col = col as u16;
      self.cursor.wrap_pending = full && autowrap;
      if let Some(off) = stop_off {
        return &text[off..];
      }
      if char_iter.as_str().is_empty() {
        return "";
      }
      // More scalars remain: stay on the fast loop across line wraps only when
      // autowrap is enabled and the next scalar is also a wide ideograph. Narrow
      // scalars and trailing combining marks can still land on the last column
      // (or attach across wrap_pending) in the generic path without wrapping.
      if col + 1 >= cols {
        if !autowrap
          || !char_iter
            .as_str()
            .chars()
            .next()
            .is_some_and(is_wide_ideograph)
        {
          return char_iter.as_str();
        }
        let wrap_rev = self.next_gen();
        self.commit_wrap(wrap_rev);
        continue;
      }
      // Same row, next pair fits: re-borrow and keep writing.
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

  /// Writes one printable Unicode scalar at the cursor, handling autowrap and CJK wide glyphs.
  pub fn put_char(&mut self, ch: char) {
    let mut buf = [0u8; 4];
    self.put_utf8_run(ch.encode_utf8(&mut buf));
  }
}
