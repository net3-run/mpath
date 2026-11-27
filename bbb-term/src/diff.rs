use std::fmt::Write as _;

use mpath_codec::{
  Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer, decode_vec_bounded,
  encode_slice,
};
use unicode_width::UnicodeWidthChar;

use crate::{
  cell::{Cell, Color, Row, attr},
  error::{Error, Result},
  grid::{MAX_OSC_QUEUE, Screen, term_mode},
};

const MAX_ROW_RUN: usize = 4096;
const MAX_PATCH_ROW: usize = 2048;
const MAX_OSC_BATCH: usize = 16;
const MAX_OSC_ITEM_LEN: usize = 128 * 1024;

/// Run-length encoded contiguous segment of cells sharing `(fg, bg, attr)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CellRun {
  RepeatBlank {
    cnt: u16,
    fg: u32,
    bg: u32,
    attr: u16,
  },
  Text {
    fg: u32,
    bg: u32,
    attr: u16,
    text: String,
  },
}

impl Encode for CellRun {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    match self {
      Self::RepeatBlank { cnt, fg, bg, attr } => {
        w.u8(0)?;
        w.u16_be(*cnt)?;
        w.u32_be(*fg)?;
        w.u32_be(*bg)?;
        w.u16_be(*attr)
      }
      Self::Text { fg, bg, attr, text } => {
        w.u8(1)?;
        w.u32_be(*fg)?;
        w.u32_be(*bg)?;
        w.u16_be(*attr)?;
        text.encode(w)
      }
    }
  }
}

impl<'de> Decode<'de> for CellRun {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    match r.u8()? {
      0 => Ok(Self::RepeatBlank {
        cnt: r.u16_be()?,
        fg: r.u32_be()?,
        bg: r.u32_be()?,
        attr: r.u16_be()?,
      }),
      1 => Ok(Self::Text {
        fg: r.u32_be()?,
        bg: r.u32_be()?,
        attr: r.u16_be()?,
        text: String::decode(r)?,
      }),
      _ => Err(CodecError::Enum),
    }
  }
}

/// Patched row carrying RLE runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowPatch {
  pub row_idx: u16,
  pub wrapped: bool,
  pub run_li: Vec<CellRun>,
}

impl Encode for RowPatch {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u16_be(self.row_idx)?;
    w.bool(self.wrapped)?;
    encode_slice(w, &self.run_li, MAX_ROW_RUN)
  }
}

impl<'de> Decode<'de> for RowPatch {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self {
      row_idx: r.u16_be()?,
      wrapped: r.bool()?,
      run_li: decode_vec_bounded(r, MAX_ROW_RUN)?,
    })
  }
}

/// Optional scroll hint indicating `lines` rows shifted upward inside the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrollHint {
  pub lines: u16,
}

impl Encode for ScrollHint {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u16_be(self.lines)
  }
}

impl<'de> Decode<'de> for ScrollHint {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self { lines: r.u16_be()? })
  }
}

/// Compact wire diff transforming a baseline [`Screen`] into a newer [`Screen`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameDiff {
  pub cols: u16,
  pub rows: u16,
  pub cursor_col: u16,
  pub cursor_row: u16,
  pub cursor_fg: u32,
  pub cursor_bg: u32,
  pub cursor_attr: u16,
  pub cursor_style: u8,
  pub mode: u16,
  pub mouse_mode: u16,
  pub kbd_flags: u16,
  pub modify_other_keys: u8,
  pub bell_cnt: u32,
  pub title_opt: Option<String>,
  pub osc_li: Vec<(u64, Vec<u8>)>,
  pub scroll_opt: Option<ScrollHint>,
  pub patch_li: Vec<RowPatch>,
}

fn encode_osc_li(osc_li: &[(u64, Vec<u8>)], w: &mut Writer<'_>) -> CodecResult<()> {
  let cnt = osc_li.len().min(MAX_OSC_BATCH);
  w.u16_be(cnt as u16)?;
  for (seq, raw) in osc_li.iter().take(cnt) {
    w.u64_be(*seq)?;
    let len = u32::try_from(raw.len()).map_err(|_| CodecError::BufferFull)?;
    w.u32_be(len)?;
    w.buf(raw)?;
  }
  Ok(())
}

fn decode_osc_li(r: &mut Reader<'_>) -> CodecResult<Vec<(u64, Vec<u8>)>> {
  let cnt = usize::from(r.u16_be()?);
  if cnt > MAX_OSC_BATCH {
    return Err(CodecError::BufferFull);
  }
  let mut out = Vec::with_capacity(cnt);
  for _ in 0..cnt {
    let seq = r.u64_be()?;
    let len = usize::try_from(r.u32_be()?).map_err(|_| CodecError::Truncated)?;
    if len > MAX_OSC_ITEM_LEN {
      return Err(CodecError::BufferFull);
    }
    let raw = r.take(len)?.to_vec();
    out.push((seq, raw));
  }
  Ok(out)
}

impl Encode for FrameDiff {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u16_be(self.cols)?;
    w.u16_be(self.rows)?;
    w.u16_be(self.cursor_col)?;
    w.u16_be(self.cursor_row)?;
    w.u32_be(self.cursor_fg)?;
    w.u32_be(self.cursor_bg)?;
    w.u16_be(self.cursor_attr)?;
    w.u8(self.cursor_style)?;
    w.u16_be(self.mode)?;
    w.u16_be(self.mouse_mode)?;
    w.u16_be(self.kbd_flags)?;
    w.u8(self.modify_other_keys)?;
    w.u32_be(self.bell_cnt)?;
    self.title_opt.encode(w)?;
    encode_osc_li(&self.osc_li, w)?;
    self.scroll_opt.encode(w)?;
    encode_slice(w, &self.patch_li, MAX_PATCH_ROW)
  }
}

impl<'de> Decode<'de> for FrameDiff {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self {
      cols: r.u16_be()?,
      rows: r.u16_be()?,
      cursor_col: r.u16_be()?,
      cursor_row: r.u16_be()?,
      cursor_fg: r.u32_be()?,
      cursor_bg: r.u32_be()?,
      cursor_attr: r.u16_be()?,
      cursor_style: r.u8()?,
      mode: r.u16_be()?,
      mouse_mode: r.u16_be()?,
      kbd_flags: r.u16_be()?,
      modify_other_keys: r.u8()?,
      bell_cnt: r.u32_be()?,
      title_opt: Option::<String>::decode(r)?,
      osc_li: decode_osc_li(r)?,
      scroll_opt: Option::<ScrollHint>::decode(r)?,
      patch_li: decode_vec_bounded(r, MAX_PATCH_ROW)?,
    })
  }
}

fn encode_row_runs(row: &Row) -> Vec<CellRun> {
  let mut out = Vec::new();
  let mut idx = 0usize;
  let cells = &row.cell_li;
  while idx < cells.len() {
    let first = cells[idx];
    if first.is_wide_cont() {
      idx += 1;
      continue;
    }
    if first.ch == ' ' && first.width == 1 {
      let mut cnt = 1u16;
      while idx + usize::from(cnt) < cells.len() {
        let c = cells[idx + usize::from(cnt)];
        if c.ch == ' '
          && c.width == 1
          && c.fg == first.fg
          && c.bg == first.bg
          && c.attr == first.attr
        {
          cnt += 1;
        } else {
          break;
        }
      }
      out.push(CellRun::RepeatBlank {
        cnt,
        fg: first.fg,
        bg: first.bg,
        attr: first.attr,
      });
      idx += usize::from(cnt);
    } else {
      let fg = first.fg;
      let bg = first.bg;
      let run_attr = first.attr & !attr::WIDE_CONT;
      let mut text = String::new();
      while idx < cells.len() {
        let c = cells[idx];
        if c.is_wide_cont() {
          idx += 1;
          continue;
        }
        if c.ch == ' ' && c.width == 1 {
          break;
        }
        if c.fg == fg && c.bg == bg && (c.attr & !attr::WIDE_CONT) == run_attr {
          text.push(c.ch);
          idx += if c.width == 2 { 2 } else { 1 };
        } else {
          break;
        }
      }
      out.push(CellRun::Text {
        fg,
        bg,
        attr: run_attr,
        text,
      });
    }
  }
  out
}

fn decode_row_runs(run_li: &[CellRun], cols: u16, wrapped: bool, rev: u64) -> Row {
  let mut cell_li = Vec::with_capacity(usize::from(cols));
  for run in run_li {
    match run {
      CellRun::RepeatBlank { cnt, fg, bg, attr } => {
        let cell = Cell::blank_with(*fg, *bg, *attr);
        let room = usize::from(cols).saturating_sub(cell_li.len());
        let take = usize::from(*cnt).min(room);
        cell_li.resize(cell_li.len() + take, cell);
      }
      CellRun::Text { fg, bg, attr, text } => {
        for ch in text.chars() {
          if cell_li.len() >= usize::from(cols) {
            break;
          }
          let w = UnicodeWidthChar::width(ch).unwrap_or(1);
          if w >= 2 && cell_li.len() + 1 < usize::from(cols) {
            cell_li.push(Cell::new(ch, *fg, *bg, *attr, 2));
            cell_li.push(Cell::new(' ', *fg, *bg, *attr | attr::WIDE_CONT, 0));
          } else {
            cell_li.push(Cell::new(ch, *fg, *bg, *attr, 1));
          }
        }
      }
    }
  }
  if cell_li.len() < usize::from(cols) {
    cell_li.resize(usize::from(cols), Cell::BLANK);
  }
  Row {
    cell_li,
    rev,
    wrapped,
  }
}

fn rows_equal_content(a: &Row, b: &Row) -> bool {
  a.wrapped == b.wrapped && a.cell_li == b.cell_li
}

fn detect_scroll_up(base_li: &[Row], next_li: &[Row]) -> Option<u16> {
  if base_li.len() != next_li.len() || base_li.len() < 3 {
    return None;
  }
  let n = base_li.len();
  // Look for the first shift `k in 1..n/2` where >= half of remaining rows match verbatim.
  let max_shift = (n / 2).max(1);
  for shift in 1..=max_shift {
    let remain = n - shift;
    let matches = (0..remain)
      .filter(|&r| rows_equal_content(&next_li[r], &base_li[r + shift]))
      .count();
    if matches >= 2 && matches * 2 >= remain {
      return Some(shift as u16);
    }
  }
  None
}

/// Computes a minimal [`FrameDiff`] from `base` (if synchronized) to `next`.
#[must_use]
pub fn diff_screen(base: Option<&Screen>, next: &Screen) -> FrameDiff {
  let next_rows = next.active_row_li();
  let mut scroll_opt = None;
  let mut patch_li = Vec::new();

  match base {
    Some(prev)
      if prev.cols == next.cols
        && prev.rows == next.rows
        && prev.is_alt_screen() == next.is_alt_screen() =>
    {
      let prev_rows = prev.active_row_li();
      if let Some(shift) = detect_scroll_up(prev_rows, next_rows) {
        scroll_opt = Some(ScrollHint { lines: shift });
        let shift_usize = usize::from(shift);
        for (idx, next_row) in next_rows.iter().enumerate() {
          let unchanged = idx + shift_usize < prev_rows.len()
            && rows_equal_content(&prev_rows[idx + shift_usize], next_row);
          if !unchanged {
            patch_li.push(RowPatch {
              row_idx: idx as u16,
              wrapped: next_row.wrapped,
              run_li: encode_row_runs(next_row),
            });
          }
        }
      } else {
        for (idx, (prev_row, next_row)) in prev_rows.iter().zip(next_rows.iter()).enumerate() {
          if prev_row.rev != next_row.rev && !rows_equal_content(prev_row, next_row) {
            patch_li.push(RowPatch {
              row_idx: idx as u16,
              wrapped: next_row.wrapped,
              run_li: encode_row_runs(next_row),
            });
          }
        }
      }
    }
    _ => {
      patch_li.reserve(next_rows.len());
      for (idx, row) in next_rows.iter().enumerate() {
        patch_li.push(RowPatch {
          row_idx: idx as u16,
          wrapped: row.wrapped,
          run_li: encode_row_runs(row),
        });
      }
    }
  }

  let title_opt = match base {
    Some(prev) if prev.title_rev == next.title_rev && prev.title == next.title => None,
    _ if !next.title.is_empty() => Some(next.title.clone()),
    Some(_) => Some(String::new()),
    None => None,
  };

  let base_osc_seq = base.map_or(0, |p| p.osc_seq);
  let osc_li: Vec<(u64, Vec<u8>)> = next
    .osc_li
    .iter()
    .filter(|(seq, _)| *seq > base_osc_seq)
    .cloned()
    .collect();

  FrameDiff {
    cols: next.cols,
    rows: next.rows,
    cursor_col: next.cursor.col,
    cursor_row: next.cursor.row,
    cursor_fg: next.cursor.fg,
    cursor_bg: next.cursor.bg,
    cursor_attr: next.cursor.attr,
    cursor_style: next.cursor_style,
    mode: next.mode,
    mouse_mode: next.mouse_mode,
    kbd_flags: next.kbd_flags(),
    modify_other_keys: next.modify_other_keys,
    bell_cnt: next.bell_cnt,
    title_opt,
    osc_li,
    scroll_opt,
    patch_li,
  }
}

/// Applies `diff` in place onto `screen`.
pub fn apply_diff(screen: &mut Screen, diff: &FrameDiff) -> Result<()> {
  if diff.cols == 0 || diff.rows == 0 {
    return Err(Error::InvalidScreen);
  }
  if screen.cols != diff.cols || screen.rows != diff.rows {
    screen.resize(diff.cols, diff.rows);
  }
  screen.mode = diff.mode;
  screen.mouse_mode = diff.mouse_mode;
  screen.cursor_style = diff.cursor_style.min(6);
  screen.set_kbd_flags(diff.kbd_flags);
  screen.modify_other_keys = diff.modify_other_keys.min(2);
  screen.bell_cnt = diff.bell_cnt;
  if let Some(ref title) = diff.title_opt {
    screen.title.clear();
    screen.title.push_str(title);
    screen.title_rev = screen.title_rev.wrapping_add(1);
  }
  for (seq, raw) in &diff.osc_li {
    if *seq > screen.osc_seq {
      screen.osc_seq = *seq;
      screen.osc_li.push_back((*seq, raw.clone()));
      while screen.osc_li.len() > MAX_OSC_QUEUE {
        screen.osc_li.pop_front();
      }
    }
  }
  if let Some(hint) = diff.scroll_opt {
    screen.scroll_up_range(0, screen.rows - 1, hint.lines);
  }
  let rev = screen.next_gen();
  let cols = diff.cols;
  let rows_len = usize::from(diff.rows);
  let target_rows = screen.active_row_li_mut();
  for patch in &diff.patch_li {
    let idx = usize::from(patch.row_idx);
    if idx >= rows_len {
      return Err(Error::InvalidFrame);
    }
    target_rows[idx] = decode_row_runs(&patch.run_li, cols, patch.wrapped, rev);
  }
  screen.cursor.col = diff.cursor_col.min(diff.cols - 1);
  screen.cursor.row = diff.cursor_row.min(diff.rows - 1);
  screen.cursor.fg = diff.cursor_fg;
  screen.cursor.bg = diff.cursor_bg;
  screen.cursor.attr = diff.cursor_attr;
  screen.cursor.wrap_pending = false;
  Ok(())
}

fn push_sgr(out: &mut String, cur: (u32, u32, u16), next: (u32, u32, u16)) {
  if cur == next {
    return;
  }
  let (cur_fg, cur_bg, cur_attr) = cur;
  let (fg, bg, new_attr) = next;
  let clear_attr = (cur_attr & !new_attr) != 0;
  let need_reset = clear_attr
    || (cur_fg != 0 && fg == 0)
    || (cur_bg != 0 && bg == 0)
    || (fg == 0 && bg == 0 && new_attr == 0);

  out.push_str("\x1b[");
  let mut first = true;
  let mut sep = |s: &mut String| {
    if first {
      first = false;
    } else {
      s.push(';');
    }
  };
  let (eff_fg, eff_bg, eff_attr) = if need_reset {
    sep(out);
    out.push('0');
    (0, 0, 0)
  } else {
    (cur_fg, cur_bg, cur_attr)
  };
  let added = new_attr & !eff_attr;
  for (flag, code) in [
    (attr::BOLD, "1"),
    (attr::DIM, "2"),
    (attr::ITALIC, "3"),
    (attr::BLINK, "5"),
    (attr::REVERSE, "7"),
    (attr::HIDDEN, "8"),
    (attr::STRIKE, "9"),
  ] {
    if (added & flag) != 0 {
      sep(out);
      out.push_str(code);
    }
  }
  let eff_ul = attr::underline_style(eff_attr);
  let new_ul = attr::underline_style(new_attr);
  if new_ul != eff_ul && new_ul != 0 {
    sep(out);
    if new_ul == attr::UL_SINGLE {
      out.push('4');
    } else {
      let _ = write!(out, "4:{new_ul}");
    }
  }
  if fg != eff_fg && fg != 0 {
    let c = Color(fg);
    if let Some(idx) = c.as_indexed() {
      if idx < 8 {
        sep(out);
        let _ = write!(out, "{}", 30 + idx);
      } else if idx < 16 {
        sep(out);
        let _ = write!(out, "{}", 82 + idx);
      } else {
        sep(out);
        let _ = write!(out, "38;5;{idx}");
      }
    } else if let Some((r, g, b)) = c.as_rgb() {
      sep(out);
      let _ = write!(out, "38;2;{r};{g};{b}");
    }
  }
  if bg != eff_bg && bg != 0 {
    let c = Color(bg);
    if let Some(idx) = c.as_indexed() {
      if idx < 8 {
        sep(out);
        let _ = write!(out, "{}", 40 + idx);
      } else if idx < 16 {
        sep(out);
        let _ = write!(out, "{}", 92 + idx);
      } else {
        sep(out);
        let _ = write!(out, "48;5;{idx}");
      }
    } else if let Some((r, g, b)) = c.as_rgb() {
      sep(out);
      let _ = write!(out, "48;2;{r};{g};{b}");
    }
  }
  out.push('m');
}

/// Renders minimal ANSI/ECMA-48 escape sequence transforming `prev` into `next`.
pub fn render_ansi(prev: Option<&Screen>, next: &Screen, out: &mut Vec<u8>) {
  // Emit one-shot non-cell side effects (bell, window title, OSC passthrough) before BSU/ESU.
  if let Some(p) = prev
    && p.bell_cnt != next.bell_cnt
  {
    out.push(0x07);
  }
  let title_changed = match prev {
    Some(p) => p.title != next.title,
    None => !next.title.is_empty(),
  };
  if title_changed {
    out.extend_from_slice(b"\x1b]0;");
    out.extend_from_slice(next.title.as_bytes());
    out.push(0x07);
  }
  let prev_osc_seq = prev.map_or(0, |p| p.osc_seq);
  for (seq, raw) in &next.osc_li {
    if *seq > prev_osc_seq {
      out.extend_from_slice(b"\x1b]");
      out.extend_from_slice(raw);
      out.push(0x07);
    }
  }

  let mut buf = String::with_capacity(1024);

  let full_redraw = match prev {
    Some(p) => {
      p.cols != next.cols || p.rows != next.rows || p.is_alt_screen() != next.is_alt_screen()
    }
    None => true,
  };

  let mut cur_sgr = (0u32, 0u32, 0u16);
  let mut cur_x: i32 = -1;
  let mut cur_y: i32 = -1;

  if full_redraw {
    buf.push_str("\x1b[?25l\x1b[0m\x1b[H\x1b[2J");
    cur_x = 0;
    cur_y = 0;
  }

  let next_rows = next.active_row_li();
  for (r_idx, next_row) in next_rows.iter().enumerate() {
    let prev_row_opt = if full_redraw {
      None
    } else {
      prev.and_then(|p| p.active_row_li().get(r_idx))
    };
    if let Some(pr) = prev_row_opt
      && rows_equal_content(pr, next_row)
    {
      continue;
    }

    // Find trailing default blanks to emit `\x1b[K` instead of trailing spaces.
    let mut visible_end = next_row.cell_li.len();
    while visible_end > 0 && next_row.cell_li[visible_end - 1].is_blank() {
      visible_end -= 1;
    }
    let prev_non_blank_end = prev_row_opt.map_or(0, |pr| {
      let mut end = pr.cell_li.len();
      while end > 0 && pr.cell_li[end - 1].is_blank() {
        end -= 1;
      }
      end
    });

    let mut c_idx = 0usize;
    while c_idx < visible_end {
      let cell = next_row.cell_li[c_idx];
      if cell.is_wide_cont() {
        c_idx += 1;
        continue;
      }
      if let Some(pr) = prev_row_opt
        && pr.cell_li.get(c_idx) == Some(&cell)
      {
        c_idx += if cell.width == 2 { 2 } else { 1 };
        continue;
      }
      if cur_y != r_idx as i32 || cur_x != c_idx as i32 {
        let _ = write!(buf, "\x1b[{};{}H", r_idx + 1, c_idx + 1);
        cur_y = r_idx as i32;
        cur_x = c_idx as i32;
      }
      let next_sgr = (cell.fg, cell.bg, cell.attr & !attr::WIDE_CONT);
      push_sgr(&mut buf, cur_sgr, next_sgr);
      cur_sgr = next_sgr;
      buf.push(cell.ch);
      let step = if cell.width == 2 { 2 } else { 1 };
      cur_x += step;
      c_idx += step as usize;
    }

    if visible_end < next_row.cell_li.len()
      && (full_redraw || prev_non_blank_end > visible_end)
      && (visible_end > 0 || full_redraw || prev_non_blank_end > 0)
    {
      if cur_y != r_idx as i32 || cur_x != visible_end as i32 {
        let _ = write!(buf, "\x1b[{};{}H", r_idx + 1, visible_end + 1);
        cur_y = r_idx as i32;
        cur_x = visible_end as i32;
      }
      push_sgr(&mut buf, cur_sgr, (0, 0, 0));
      cur_sgr = (0, 0, 0);
      if !full_redraw || visible_end < next_row.cell_li.len() {
        buf.push_str("\x1b[K");
      }
    }
  }

  // Sync modes (app_cursor, app_keypad, bracketed paste, focus, mouse, kbd, cursor style).
  let prev_mode = prev.map_or(0, |p| p.mode);
  let prev_mouse = prev.map_or(0, |p| p.mouse_mode);
  if full_redraw || (prev_mode & term_mode::APP_CURSOR) != (next.mode & term_mode::APP_CURSOR) {
    buf.push_str(if next.has_mode(term_mode::APP_CURSOR) {
      "\x1b[?1h"
    } else {
      "\x1b[?1l"
    });
  }
  if full_redraw || (prev_mode & term_mode::APP_KEYPAD) != (next.mode & term_mode::APP_KEYPAD) {
    buf.push_str(if next.has_mode(term_mode::APP_KEYPAD) {
      "\x1b="
    } else {
      "\x1b>"
    });
  }
  if full_redraw
    || (prev_mode & term_mode::BRACKETED_PASTE) != (next.mode & term_mode::BRACKETED_PASTE)
  {
    buf.push_str(if next.has_mode(term_mode::BRACKETED_PASTE) {
      "\x1b[?2004h"
    } else {
      "\x1b[?2004l"
    });
  }
  if full_redraw || (prev_mode & term_mode::FOCUS_EVENT) != (next.mode & term_mode::FOCUS_EVENT) {
    buf.push_str(if next.has_mode(term_mode::FOCUS_EVENT) {
      "\x1b[?1004h"
    } else {
      "\x1b[?1004l"
    });
  }
  if full_redraw
    || prev_mouse != next.mouse_mode
    || (prev_mode & term_mode::SGR_MOUSE) != (next.mode & term_mode::SGR_MOUSE)
  {
    if next.mouse_mode == 0 {
      buf.push_str("\x1b[?1003l\x1b[?1002l\x1b[?1000l\x1b[?1006l");
    } else {
      if prev_mouse != 0 && prev_mouse != next.mouse_mode {
        let _ = write!(buf, "\x1b[?{}l", prev_mouse);
      }
      let _ = write!(buf, "\x1b[?{}h", next.mouse_mode);
      buf.push_str(if next.has_mode(term_mode::SGR_MOUSE) {
        "\x1b[?1006h"
      } else {
        "\x1b[?1006l"
      });
    }
  }
  let prev_kbd = prev.map_or(0, Screen::kbd_flags);
  let next_kbd = next.kbd_flags();
  if prev_kbd != next_kbd || (full_redraw && next_kbd != 0) {
    let _ = write!(buf, "\x1b[={next_kbd};1u");
  }
  let prev_mok = prev.map_or(0, |p| p.modify_other_keys);
  if prev_mok != next.modify_other_keys || (full_redraw && next.modify_other_keys != 0) {
    let _ = write!(buf, "\x1b[>4;{}m", next.modify_other_keys);
  }
  let prev_cs = prev.map_or(0, |p| p.cursor_style);
  if prev_cs != next.cursor_style || (full_redraw && next.cursor_style != 0) {
    let _ = write!(buf, "\x1b[{} q", next.cursor_style);
  }

  let cursor_moved = full_redraw
    || cur_x != -1
    || cur_y != -1
    || prev.is_none_or(|p| p.cursor.row != next.cursor.row || p.cursor.col != next.cursor.col);
  if cursor_moved {
    let _ = write!(buf, "\x1b[{};{}H", next.cursor.row + 1, next.cursor.col + 1);
  }
  if full_redraw
    || (prev_mode & term_mode::CURSOR_VISIBLE) != (next.mode & term_mode::CURSOR_VISIBLE)
  {
    buf.push_str(if next.has_mode(term_mode::CURSOR_VISIBLE) {
      "\x1b[?25h"
    } else {
      "\x1b[?25l"
    });
  }
  push_sgr(&mut buf, cur_sgr, (0, 0, 0));

  if !buf.is_empty() {
    out.extend_from_slice(b"\x1b[?2026h");
    out.extend_from_slice(buf.as_bytes());
    out.extend_from_slice(b"\x1b[?2026l");
  }
}
