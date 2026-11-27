use std::{cmp::Ordering, rc::Rc};

use ihash::{HashMap, HashMapExt};
use mpath_codec::{
  Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer, decode_vec_bounded,
  encode_slice,
};
use unicode_width::UnicodeWidthChar;

use crate::{
  cell::{Cell, Color, Row, attr, shared_blank_row},
  error::{Error, Result},
  grid::{MAX_OSC_QUEUE, RowBuf, Screen, term_mode},
};

const MAX_ROW_RUN: usize = 4096;
const MAX_PATCH_ROW: usize = 2048;
const MAX_OSC_BATCH: usize = 16;
const MAX_OSC_ITEM_LEN: usize = 128 * 1024;
const STACK_SCROLL_ROWS: usize = 256;

const HDR_FULL: u16 = 1 << 0;
const HDR_CURSOR_POS: u16 = 1 << 1;
const HDR_CURSOR_STYLE: u16 = 1 << 2;
const HDR_MODES: u16 = 1 << 3;
const HDR_BELL: u16 = 1 << 4;
const HDR_TITLE: u16 = 1 << 5;
const HDR_OSC: u16 = 1 << 6;
const HDR_SCROLL: u16 = 1 << 7;
const HDR_ROWS: u16 = 1 << 8;

const ROW_BLANK: u8 = 1 << 0;
const ROW_WRAPPED: u8 = 1 << 1;
const ROW_SPARSE: u8 = 1 << 2;
const ROW_CLEAR_TAIL: u8 = 1 << 3;

const RUN_TEXT: u8 = 1 << 7;
const RUN_FG: u8 = 1 << 6;
const RUN_BG: u8 = 1 << 5;
const RUN_ATTR: u8 = 1 << 4;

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

/// Optional scroll hint indicating vertical shift (`delta > 0` up, `delta < 0` down)
/// inside inclusive row margins `[top..=bottom]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrollHint {
  pub top: u16,
  pub bottom: u16,
  pub delta: i16,
}

impl Encode for ScrollHint {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u16_be(self.top)?;
    w.u16_be(self.bottom)?;
    w.i16_be(self.delta)
  }
}

impl<'de> Decode<'de> for ScrollHint {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self {
      top: r.u16_be()?,
      bottom: r.u16_be()?,
      delta: r.i16_be()?,
    })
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

#[inline]
fn rows_equal_rc(a: &Rc<Row>, b: &Rc<Row>) -> bool {
  Rc::ptr_eq(a, b)
    || (a.occ == b.occ
      && a.wrapped == b.wrapped
      && a.cell_li.len() == b.cell_li.len()
      && a.fingerprint() == b.fingerprint()
      && **a == **b)
}

#[inline]
fn scrolled_prev_row(prev: &RowBuf, r_idx: usize, hint: ScrollHint) -> (Option<&Rc<Row>>, bool) {
  let top = usize::from(hint.top);
  let bottom = usize::from(hint.bottom);
  if r_idx < top || r_idx > bottom {
    return (prev.get_rc(r_idx), false);
  }
  if hint.delta > 0 {
    let shift = usize::from(hint.delta.unsigned_abs());
    if r_idx + shift <= bottom {
      (prev.get_rc(r_idx + shift), false)
    } else {
      (None, true)
    }
  } else {
    let shift = usize::from(hint.delta.unsigned_abs());
    if r_idx >= top + shift {
      (prev.get_rc(r_idx - shift), false)
    } else {
      (None, true)
    }
  }
}

/// O(R) fingerprint histogram scroll detector supporting full-screen up/down and
/// `DECSTBM` partial scroll regions while skipping blank-row hash collisions.
#[must_use]
pub(crate) fn detect_scroll(prev: &RowBuf, next: &RowBuf) -> Option<ScrollHint> {
  let n = prev.len();
  if n != next.len() || n < 3 {
    return None;
  }

  let mut prev_fp_map: HashMap<u64, u16> = HashMap::with_capacity(n);
  for r in 0..n {
    let row = prev.row(r);
    if row.is_blank_cells() {
      continue;
    }
    prev_fp_map
      .entry(row.fingerprint())
      .and_modify(|slot| *slot = u16::MAX)
      .or_insert(r as u16);
  }
  if prev_fp_map.is_empty() {
    return None;
  }

  let max_delta = n - 1;
  let vote_len = max_delta * 2 + 1;
  let mut stack_votes = [0u16; STACK_SCROLL_ROWS * 2];
  let mut heap_votes;
  let votes: &mut [u16] = if vote_len <= stack_votes.len() {
    &mut stack_votes[..vote_len]
  } else {
    heap_votes = vec![0u16; vote_len];
    &mut heap_votes
  };

  for r in 0..n {
    let row = next.row(r);
    if row.is_blank_cells() {
      continue;
    }
    if let Some(&prev_r) = prev_fp_map.get(&row.fingerprint())
      && prev_r != u16::MAX
    {
      let delta = i32::from(prev_r) - r as i32;
      if delta != 0 {
        let idx = (delta + max_delta as i32) as usize;
        votes[idx] = votes[idx].saturating_add(1);
      }
    }
  }

  let mut best_votes = 0u16;
  let mut best_delta = 0i32;
  for (idx, &cnt) in votes.iter().enumerate() {
    if cnt == 0 {
      continue;
    }
    let delta = idx as i32 - max_delta as i32;
    if delta == 0 {
      continue;
    }
    if cnt > best_votes || (cnt == best_votes && delta.abs() < best_delta.abs()) {
      best_votes = cnt;
      best_delta = delta;
    }
  }
  if best_votes == 0 || best_delta == 0 {
    return None;
  }

  let shift = usize::try_from(best_delta.unsigned_abs()).ok()?;
  if shift >= n {
    return None;
  }

  let mut first_match: Option<usize> = None;
  let mut last_match = 0usize;
  let mut match_cnt = 0usize;
  if best_delta > 0 {
    for r in 0..(n - shift) {
      let next_rc = next.row_rc(r);
      if !next_rc.is_blank_cells() && rows_equal_rc(prev.row_rc(r + shift), next_rc) {
        if first_match.is_none() {
          first_match = Some(r);
        }
        last_match = r;
        match_cnt += 1;
      }
    }
  } else {
    for r in shift..n {
      let next_rc = next.row_rc(r);
      if !next_rc.is_blank_cells() && rows_equal_rc(prev.row_rc(r - shift), next_rc) {
        if first_match.is_none() {
          first_match = Some(r);
        }
        last_match = r;
        match_cnt += 1;
      }
    }
  }
  let first = first_match?;
  if match_cnt == 0 {
    return None;
  }

  let (raw_top, raw_bottom) = if best_delta > 0 {
    (first, (last_match + shift).min(n - 1))
  } else {
    (first - shift, last_match)
  };

  let fixed_top_end = (0..raw_top)
    .rfind(|&r| !next.row(r).is_blank_cells() && rows_equal_rc(prev.row_rc(r), next.row_rc(r)))
    .map_or(0, |r| r + 1);
  let fixed_bot_start = ((raw_bottom + 1)..n)
    .find(|&r| !next.row(r).is_blank_cells() && rows_equal_rc(prev.row_rc(r), next.row_rc(r)))
    .unwrap_or(n);

  let top = fixed_top_end;
  let bottom = fixed_bot_start - 1;
  if top >= bottom || shift > bottom - top {
    return None;
  }

  let hint = ScrollHint {
    top: top as u16,
    bottom: bottom as u16,
    delta: best_delta as i16,
  };
  let mut no_scroll_dirty = 0usize;
  let mut with_scroll_dirty = 0usize;
  for r in top..=bottom {
    let next_rc = next.row_rc(r);
    if !rows_equal_rc(prev.row_rc(r), next_rc) {
      no_scroll_dirty += 1;
    }
    let unchanged_after = match scrolled_prev_row(prev, r, hint) {
      (Some(pr), _) => rows_equal_rc(pr, next_rc),
      (None, _) => next_rc.is_blank_cells(),
    };
    if !unchanged_after {
      with_scroll_dirty += 1;
    }
  }

  if with_scroll_dirty + 1 < no_scroll_dirty {
    Some(hint)
  } else {
    None
  }
}

fn encode_row_runs(row: &Row) -> Vec<CellRun> {
  let limit = usize::from(row.occ).min(row.cell_li.len());
  let cells = &row.cell_li[..limit];
  let mut out = Vec::new();
  let mut idx = 0usize;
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
      let mut byte_len = 0usize;
      let mut scan = idx;
      while scan < cells.len() {
        let c = cells[scan];
        if c.is_wide_cont() {
          scan += 1;
          continue;
        }
        if c.ch == ' ' && c.width == 1 {
          break;
        }
        if c.fg == fg && c.bg == bg && (c.attr & !attr::WIDE_CONT) == run_attr {
          byte_len += c.ch.len_utf8();
          scan += if c.width == 2 { 2 } else { 1 };
        } else {
          break;
        }
      }
      let mut text = String::with_capacity(byte_len);
      while idx < scan {
        let c = cells[idx];
        if c.is_wide_cont() {
          idx += 1;
          continue;
        }
        text.push(c.ch);
        idx += if c.width == 2 { 2 } else { 1 };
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

fn fill_row_from_runs(row: &mut Row, run_li: &[CellRun], cols: u16, wrapped: bool, rev: u64) {
  let target = usize::from(cols);
  row.cell_li.clear();
  row.cell_li.reserve(target);
  for run in run_li {
    match run {
      CellRun::RepeatBlank { cnt, fg, bg, attr } => {
        let cell = Cell::blank_with(*fg, *bg, *attr);
        let room = target.saturating_sub(row.cell_li.len());
        let take = usize::from(*cnt).min(room);
        row.cell_li.resize(row.cell_li.len() + take, cell);
      }
      CellRun::Text { fg, bg, attr, text } => {
        for ch in text.chars() {
          if row.cell_li.len() >= target {
            break;
          }
          let w = UnicodeWidthChar::width(ch).unwrap_or(1);
          if w >= 2 && row.cell_li.len() + 1 < target {
            row.cell_li.push(Cell::new(ch, *fg, *bg, *attr, 2));
            row
              .cell_li
              .push(Cell::new(' ', *fg, *bg, *attr | attr::WIDE_CONT, 0));
          } else {
            row.cell_li.push(Cell::new(ch, *fg, *bg, *attr, 1));
          }
        }
      }
    }
  }
  let occ = row.cell_li.len().min(target);
  if occ < target {
    row.cell_li.resize(target, Cell::BLANK);
  }
  row.occ = occ as u16;
  row.trim_occ();
  row.wrapped = wrapped;
  row.mark_dirty(rev);
}

fn write_compact_color(w: &mut Writer<'_>, c: u32) -> CodecResult<()> {
  if c == 0 {
    return Ok(());
  }
  let col = Color(c);
  if let Some(idx) = col.as_indexed() {
    w.u8(1)?;
    w.u8(idx)
  } else if let Some((r, g, b)) = col.as_rgb() {
    w.u8(2)?;
    w.u8(r)?;
    w.u8(g)?;
    w.u8(b)
  } else {
    w.u8(3)?;
    w.u32_be(c)
  }
}

fn read_compact_color(r: &mut Reader<'_>, present: bool) -> Result<u32> {
  if !present {
    return Ok(0);
  }
  match r.u8()? {
    1 => Ok(Color::indexed(r.u8()?).0),
    2 => {
      let red = r.u8()?;
      let green = r.u8()?;
      let blue = r.u8()?;
      Ok(Color::rgb(red, green, blue).0)
    }
    3 => Ok(r.u32_be()?),
    _ => Err(Error::InvalidFrame),
  }
}

fn encode_cell_span_runs(
  cells: &[Cell],
  start: usize,
  end: usize,
  w: &mut Writer<'_>,
) -> CodecResult<()> {
  let cnt_pos = w.reserve(2)?;
  let mut run_cnt = 0u16;
  let mut idx = start;
  while idx < end {
    let first = cells[idx];
    if first.is_wide_cont() {
      idx += 1;
      continue;
    }
    let fg = first.fg;
    let bg = first.bg;
    let run_attr = first.attr & !attr::WIDE_CONT;
    let mut style_bits = 0u8;
    if fg != 0 {
      style_bits |= RUN_FG;
    }
    if bg != 0 {
      style_bits |= RUN_BG;
    }
    if run_attr != 0 {
      style_bits |= RUN_ATTR;
    }

    if first.ch == ' ' && first.width == 1 {
      let mut cnt = 1usize;
      while idx + cnt < end {
        let c = cells[idx + cnt];
        if c.ch == ' ' && c.width == 1 && c.fg == fg && c.bg == bg && c.attr == first.attr {
          cnt += 1;
        } else {
          break;
        }
      }
      w.u8(style_bits)?;
      w.varint(cnt as u64)?;
      write_compact_color(w, fg)?;
      write_compact_color(w, bg)?;
      if run_attr != 0 {
        w.u16_be(run_attr)?;
      }
      idx += cnt;
    } else {
      let mut scan = idx;
      let mut utf8_len = 0usize;
      while scan < end {
        let c = cells[scan];
        if c.is_wide_cont() {
          scan += 1;
          continue;
        }
        if c.ch == ' ' && c.width == 1 {
          break;
        }
        if c.fg == fg && c.bg == bg && (c.attr & !attr::WIDE_CONT) == run_attr {
          utf8_len += c.ch.len_utf8();
          scan += if c.width == 2 { 2 } else { 1 };
        } else {
          break;
        }
      }
      w.u8(RUN_TEXT | style_bits)?;
      write_compact_color(w, fg)?;
      write_compact_color(w, bg)?;
      if run_attr != 0 {
        w.u16_be(run_attr)?;
      }
      w.varint(utf8_len as u64)?;
      let mut enc = [0u8; 4];
      while idx < scan {
        let c = cells[idx];
        if c.is_wide_cont() {
          idx += 1;
          continue;
        }
        w.buf(c.ch.encode_utf8(&mut enc).as_bytes())?;
        idx += if c.width == 2 { 2 } else { 1 };
      }
    }
    run_cnt = run_cnt.saturating_add(1);
  }
  w.fill_u16_be(cnt_pos, run_cnt)?;
  Ok(())
}

fn encode_sparse_spans(prev: &Row, next: &Row, w: &mut Writer<'_>) -> CodecResult<usize> {
  let limit = usize::from(next.occ).min(next.cell_li.len());
  let prev_cells = &prev.cell_li;
  let next_cells = &next.cell_li;
  let span_cnt_pos = w.reserve(2)?;
  let mut span_cnt = 0u16;
  let mut c = 0usize;

  while c < limit {
    if prev_cells.get(c) == Some(&next_cells[c]) {
      c += 1;
      continue;
    }
    let mut start = c;
    if next_cells[start].is_wide_cont() && start > 0 {
      start -= 1;
    }
    let mut end = start;
    while end < limit {
      if prev_cells.get(end) != Some(&next_cells[end]) {
        let step = if next_cells[end].width == 2 { 2 } else { 1 };
        end = (end + step).min(limit);
      } else {
        // Coalesce tiny unchanged gaps up to 3 cells so sparse headers stay minimal.
        let gap_end = (end + 3).min(limit);
        if let Some(next_diff) = (end..gap_end).find(|&k| prev_cells.get(k) != Some(&next_cells[k]))
        {
          end = next_diff;
        } else {
          break;
        }
      }
    }
    w.varint(start as u64)?;
    encode_cell_span_runs(next_cells, start, end, w)?;
    span_cnt = span_cnt.saturating_add(1);
    c = end;
  }

  w.fill_u16_be(span_cnt_pos, span_cnt)?;
  Ok(span_cnt as usize)
}

fn encode_row_streaming(
  row_idx: u16,
  prev_opt: Option<&Row>,
  next_row: &Row,
  w: &mut Writer<'_>,
) -> CodecResult<()> {
  w.varint(u64::from(row_idx))?;
  if next_row.is_blank_cells() {
    w.u8(ROW_BLANK)?;
    return Ok(());
  }
  let base_flags = if next_row.wrapped { ROW_WRAPPED } else { 0 };
  if let Some(prev) = prev_opt
    && prev.cell_li.len() == next_row.cell_li.len()
  {
    let checkpoint = w.position();
    let clear_tail = next_row.occ < prev.occ;
    let flags = base_flags | ROW_SPARSE | if clear_tail { ROW_CLEAR_TAIL } else { 0 };
    w.u8(flags)?;
    if clear_tail {
      w.varint(u64::from(next_row.occ))?;
    }
    encode_sparse_spans(prev, next_row, w)?;
    let sparse_len = w.position() - checkpoint;
    let occ = usize::from(next_row.occ).min(next_row.cell_li.len());
    if sparse_len <= 1 + occ * 3 {
      return Ok(());
    }
    // Fall back to full row when full RLE is shorter or fits tighter.
    w.rewind(checkpoint);
  }

  w.u8(base_flags)?;
  let occ = usize::from(next_row.occ).min(next_row.cell_li.len());
  encode_cell_span_runs(&next_row.cell_li, 0, occ, w)
}

fn apply_span_runs(row: &mut Row, mut col: usize, cols: usize, r: &mut Reader<'_>) -> Result<()> {
  let run_cnt = usize::from(r.u16_be()?);
  if run_cnt > MAX_ROW_RUN {
    return Err(Error::InvalidFrame);
  }
  for _ in 0..run_cnt {
    let tag = r.u8()?;
    if (tag & RUN_TEXT) == 0 {
      let cnt = usize::try_from(r.varint()?).map_err(|_| Error::InvalidFrame)?;
      let fg = read_compact_color(r, (tag & RUN_FG) != 0)?;
      let bg = read_compact_color(r, (tag & RUN_BG) != 0)?;
      let cell_attr = if (tag & RUN_ATTR) != 0 {
        r.u16_be()?
      } else {
        0
      };
      let cell = Cell::blank_with(fg, bg, cell_attr);
      let end = col.saturating_add(cnt).min(cols);
      if col < end {
        row.cell_li[col..end].fill(cell);
        col = end;
      }
    } else {
      let fg = read_compact_color(r, (tag & RUN_FG) != 0)?;
      let bg = read_compact_color(r, (tag & RUN_BG) != 0)?;
      let cell_attr = if (tag & RUN_ATTR) != 0 {
        r.u16_be()?
      } else {
        0
      };
      let byte_len = usize::try_from(r.varint()?).map_err(|_| Error::InvalidFrame)?;
      if byte_len > MAX_OSC_ITEM_LEN {
        return Err(Error::InvalidFrame);
      }
      let raw = r.take(byte_len)?;
      let text = str::from_utf8(raw).map_err(|_| Error::InvalidFrame)?;
      for ch in text.chars() {
        if col >= cols {
          break;
        }
        let w = UnicodeWidthChar::width(ch).unwrap_or(1);
        if w >= 2 && col + 1 < cols {
          row.cell_li[col] = Cell::new(ch, fg, bg, cell_attr, 2);
          row.cell_li[col + 1] = Cell::new(' ', fg, bg, cell_attr | attr::WIDE_CONT, 0);
          col += 2;
        } else {
          row.cell_li[col] = Cell::new(ch, fg, bg, cell_attr, 1);
          col += 1;
        }
      }
    }
  }
  Ok(())
}

/// Returns `true` when raw encoded bytes from [`encode_diff_into`] contain a
/// full-screen snapshot capable of initializing a fresh client [`Screen`].
#[must_use]
#[inline]
pub fn diff_is_full_screen(raw: &[u8]) -> bool {
  raw.len() >= 2 && (u16::from_be_bytes([raw[0], raw[1]]) & HDR_FULL) != 0
}

/// Terminal mode bits that are worth synchronising to the client.
///
/// Synchronized output (`DEC 2026`) is a *host-side* rendering hint: the host already aggregates
/// frames for it, and the client wraps every frame in its own BSU/ESU pair, so shipping the bit
/// would only make an unrelated mode change look like a redraw trigger.
fn wire_mode(screen: &Screen) -> u16 {
  screen.mode & !term_mode::SYNC_OUTPUT
}

/// Zero-allocation streaming screen delta encoder writing directly into `w`.
pub fn encode_diff_into(
  base: Option<&Screen>,
  next: &Screen,
  w: &mut Writer<'_>,
) -> CodecResult<()> {
  let full = match base {
    Some(prev) => {
      prev.cols != next.cols
        || prev.rows != next.rows
        || prev.is_alt_screen() != next.is_alt_screen()
    }
    None => true,
  };

  let mut hdr_flags = if full { HDR_FULL } else { 0 };
  if full || base.is_none_or(|p| p.cursor.col != next.cursor.col || p.cursor.row != next.cursor.row)
  {
    hdr_flags |= HDR_CURSOR_POS;
  }
  if full
    || base.is_none_or(|p| {
      p.cursor.fg != next.cursor.fg
        || p.cursor.bg != next.cursor.bg
        || p.cursor.attr != next.cursor.attr
        || p.cursor_style != next.cursor_style
    })
  {
    hdr_flags |= HDR_CURSOR_STYLE;
  }
  if full
    || base.is_none_or(|p| {
      wire_mode(p) != wire_mode(next)
        || p.mouse_mode != next.mouse_mode
        || p.kbd_flags() != next.kbd_flags()
        || p.modify_other_keys != next.modify_other_keys
    })
  {
    hdr_flags |= HDR_MODES;
  }
  if full || base.is_none_or(|p| p.bell_cnt != next.bell_cnt) {
    hdr_flags |= HDR_BELL;
  }
  let title_opt: Option<&str> = match base {
    Some(prev) if prev.title_rev == next.title_rev && prev.title == next.title => None,
    _ if !next.title.is_empty() => Some(next.title.as_str()),
    Some(_) => Some(""),
    None => None,
  };
  if title_opt.is_some() {
    hdr_flags |= HDR_TITLE;
  }
  let base_osc_seq = base.map_or(0, |p| p.osc_seq);
  let has_osc = next.osc_li.iter().any(|(seq, _)| *seq > base_osc_seq);
  if has_osc {
    hdr_flags |= HDR_OSC;
  }

  let scroll_opt = if !full && let Some(prev) = base {
    let next_buf = next.active_buf();
    let prev_buf = prev.active_buf();
    let changed_cnt = prev_buf
      .iter()
      .zip(next_buf.iter())
      .filter(|(p, n)| p.rev != n.rev)
      .count();
    if changed_cnt >= 2 {
      detect_scroll(prev_buf, next_buf)
    } else {
      None
    }
  } else {
    None
  };
  if scroll_opt.is_some() {
    hdr_flags |= HDR_SCROLL;
  }

  let hdr_pos = w.position();
  w.u16_be(hdr_flags)?;
  w.u16_be(next.cols)?;
  w.u16_be(next.rows)?;

  if (hdr_flags & HDR_CURSOR_POS) != 0 {
    w.varint(u64::from(next.cursor.col))?;
    w.varint(u64::from(next.cursor.row))?;
  }
  if (hdr_flags & HDR_CURSOR_STYLE) != 0 {
    w.u32_be(next.cursor.fg)?;
    w.u32_be(next.cursor.bg)?;
    w.u16_be(next.cursor.attr)?;
    w.u8(next.cursor_style)?;
  }
  if (hdr_flags & HDR_MODES) != 0 {
    w.u16_be(wire_mode(next))?;
    w.u16_be(next.mouse_mode)?;
    w.u16_be(next.kbd_flags())?;
    w.u8(next.modify_other_keys)?;
  }
  if (hdr_flags & HDR_BELL) != 0 {
    w.u32_be(next.bell_cnt)?;
  }
  if let Some(title) = title_opt {
    title.encode(w)?;
  }
  if has_osc {
    let cnt = next
      .osc_li
      .iter()
      .filter(|(seq, _)| *seq > base_osc_seq)
      .count()
      .min(MAX_OSC_BATCH);
    w.u16_be(cnt as u16)?;
    for (seq, raw) in next
      .osc_li
      .iter()
      .filter(|(seq, _)| *seq > base_osc_seq)
      .take(cnt)
    {
      w.u64_be(*seq)?;
      let len = u32::try_from(raw.len()).map_err(|_| CodecError::BufferFull)?;
      w.u32_be(len)?;
      w.buf(raw)?;
    }
  }
  if let Some(hint) = scroll_opt {
    hint.encode(w)?;
  }

  let next_buf = next.active_buf();
  let rows_cnt_pos = w.reserve(2)?;
  let mut patch_cnt = 0u16;

  if full {
    for (idx, row_rc) in next_buf.iter().enumerate() {
      if !row_rc.is_blank_cells() {
        encode_row_streaming(idx as u16, None, row_rc, w)?;
        patch_cnt = patch_cnt.saturating_add(1);
      }
    }
  } else if let Some(prev) = base {
    let prev_buf = prev.active_buf();
    if let Some(hint) = scroll_opt {
      for (idx, next_rc) in next_buf.iter().enumerate() {
        let (prev_opt, is_fresh_blank) = scrolled_prev_row(prev_buf, idx, hint);
        let unchanged = match prev_opt {
          Some(pr) => rows_equal_rc(pr, next_rc),
          None => is_fresh_blank && next_rc.is_blank_cells(),
        };
        if !unchanged {
          encode_row_streaming(idx as u16, prev_opt.map(AsRef::as_ref), next_rc, w)?;
          patch_cnt = patch_cnt.saturating_add(1);
        }
      }
    } else {
      for (idx, (prev_rc, next_rc)) in prev_buf.iter().zip(next_buf.iter()).enumerate() {
        if !rows_equal_rc(prev_rc, next_rc) {
          encode_row_streaming(idx as u16, Some(prev_rc), next_rc, w)?;
          patch_cnt = patch_cnt.saturating_add(1);
        }
      }
    }
  }

  if patch_cnt > 0 {
    hdr_flags |= HDR_ROWS;
    w.fill_u16_be(hdr_pos, hdr_flags)?;
    w.fill_u16_be(rows_cnt_pos, patch_cnt)?;
  } else {
    w.rewind(rows_cnt_pos);
  }
  Ok(())
}

/// Decodes a streaming diff generated by [`encode_diff_into`] and applies it in place on `screen`.
pub fn decode_apply_diff(screen: &mut Screen, r: &mut Reader<'_>) -> Result<()> {
  let hdr_flags = r.u16_be()?;
  let cols = r.u16_be()?;
  let rows = r.u16_be()?;
  if cols == 0 || rows == 0 {
    return Err(Error::InvalidScreen);
  }
  if screen.cols != cols || screen.rows != rows {
    screen.resize(cols, rows);
  }

  if (hdr_flags & HDR_CURSOR_POS) != 0 {
    let col = u16::try_from(r.varint()?).map_err(|_| Error::InvalidFrame)?;
    let row = u16::try_from(r.varint()?).map_err(|_| Error::InvalidFrame)?;
    screen.cursor.col = col.min(cols - 1);
    screen.cursor.row = row.min(rows - 1);
  }
  if (hdr_flags & HDR_CURSOR_STYLE) != 0 {
    screen.cursor.fg = r.u32_be()?;
    screen.cursor.bg = r.u32_be()?;
    screen.cursor.attr = r.u16_be()?;
    screen.cursor_style = r.u8()?.min(6);
  }
  if (hdr_flags & HDR_MODES) != 0 {
    screen.mode = r.u16_be()?;
    if screen.is_alt_screen() {
      screen.ensure_alt_buf();
    }
    screen.mouse_mode = r.u16_be()?;
    screen.set_kbd_flags(r.u16_be()?);
    screen.modify_other_keys = r.u8()?.min(2);
  }
  if (hdr_flags & HDR_BELL) != 0 {
    screen.bell_cnt = r.u32_be()?;
  }
  if (hdr_flags & HDR_TITLE) != 0 {
    let title = String::decode(r)?;
    screen.title.clear();
    screen.title.push_str(&title);
    screen.title_rev = screen.title_rev.wrapping_add(1);
  }
  if (hdr_flags & HDR_OSC) != 0 {
    for (seq, raw) in decode_osc_li(r)? {
      if seq > screen.osc_seq {
        screen.osc_seq = seq;
        screen.osc_li.push_back((seq, raw));
        while screen.osc_li.len() > MAX_OSC_QUEUE {
          screen.osc_li.pop_front();
        }
      }
    }
  }
  if (hdr_flags & HDR_SCROLL) != 0 {
    let hint = ScrollHint::decode(r)?;
    if hint.delta > 0 {
      screen.scroll_up_range(hint.top, hint.bottom, hint.delta.unsigned_abs());
    } else if hint.delta < 0 {
      screen.scroll_down_range(hint.top, hint.bottom, hint.delta.unsigned_abs());
    }
  }
  if (hdr_flags & HDR_FULL) != 0 {
    let rev = screen.next_gen();
    screen.active_buf_mut().reset_all(cols, Cell::BLANK, rev);
  }
  if (hdr_flags & HDR_ROWS) != 0 {
    let patch_cnt = usize::from(r.u16_be()?);
    if patch_cnt > MAX_PATCH_ROW {
      return Err(Error::InvalidFrame);
    }
    let rows_usize = usize::from(rows);
    let cols_usize = usize::from(cols);
    let rev = screen.next_gen();
    let blank_rc = shared_blank_row(cols);
    let buf = screen.active_buf_mut();
    for _ in 0..patch_cnt {
      let row_idx = usize::try_from(r.varint()?).map_err(|_| Error::InvalidFrame)?;
      if row_idx >= rows_usize {
        return Err(Error::InvalidFrame);
      }
      let rflags = r.u8()?;
      if (rflags & ROW_BLANK) != 0 {
        buf.set_rc(row_idx, Rc::clone(&blank_rc));
        continue;
      }
      let wrapped = (rflags & ROW_WRAPPED) != 0;
      if (rflags & ROW_SPARSE) != 0 {
        let new_occ = if (rflags & ROW_CLEAR_TAIL) != 0 {
          Some(
            usize::try_from(r.varint()?)
              .map_err(|_| Error::InvalidFrame)?
              .min(cols_usize),
          )
        } else {
          None
        };
        let span_cnt = usize::from(r.u16_be()?);
        if span_cnt > cols_usize {
          return Err(Error::InvalidFrame);
        }
        let row = buf.row_mut(row_idx);
        if let Some(tail_start) = new_occ {
          let prev_occ = usize::from(row.occ).min(cols_usize);
          if tail_start < prev_occ {
            row.cell_li[tail_start..prev_occ].fill(Cell::BLANK);
          }
        }
        for _ in 0..span_cnt {
          let start = usize::try_from(r.varint()?)
            .map_err(|_| Error::InvalidFrame)?
            .min(cols_usize);
          apply_span_runs(row, start, cols_usize, r)?;
        }
        row.wrapped = wrapped;
        row.recompute_occ();
        row.mark_dirty(rev);
      } else {
        let row = buf.row_mut(row_idx);
        row.cell_li.fill(Cell::BLANK);
        apply_span_runs(row, 0, cols_usize, r)?;
        row.wrapped = wrapped;
        row.recompute_occ();
        row.mark_dirty(rev);
      }
    }
  }
  screen.cursor.wrap_pending = false;
  Ok(())
}

/// Computes a minimal [`FrameDiff`] from `base` (if synchronized) to `next`.
#[must_use]
pub fn diff_screen(base: Option<&Screen>, next: &Screen) -> FrameDiff {
  let next_buf = next.active_buf();
  let mut scroll_opt = None;
  let mut patch_li = Vec::new();

  match base {
    Some(prev)
      if prev.cols == next.cols
        && prev.rows == next.rows
        && prev.is_alt_screen() == next.is_alt_screen() =>
    {
      let prev_buf = prev.active_buf();
      let changed_cnt = prev_buf
        .iter()
        .zip(next_buf.iter())
        .filter(|(p, n)| p.rev != n.rev)
        .count();
      if changed_cnt >= 2
        && let Some(hint) = detect_scroll(prev_buf, next_buf)
      {
        scroll_opt = Some(hint);
        for (idx, next_rc) in next_buf.iter().enumerate() {
          let (prev_opt, is_fresh_blank) = scrolled_prev_row(prev_buf, idx, hint);
          let unchanged = match prev_opt {
            Some(pr) => rows_equal_rc(pr, next_rc),
            None => is_fresh_blank && next_rc.is_blank_cells(),
          };
          if !unchanged {
            patch_li.push(RowPatch {
              row_idx: idx as u16,
              wrapped: next_rc.wrapped,
              run_li: encode_row_runs(next_rc),
            });
          }
        }
      } else if changed_cnt > 0 {
        for (idx, (prev_rc, next_rc)) in prev_buf.iter().zip(next_buf.iter()).enumerate() {
          if prev_rc.rev != next_rc.rev && !rows_equal_rc(prev_rc, next_rc) {
            patch_li.push(RowPatch {
              row_idx: idx as u16,
              wrapped: next_rc.wrapped,
              run_li: encode_row_runs(next_rc),
            });
          }
        }
      }
    }
    _ => {
      patch_li.reserve(next_buf.len());
      for (idx, row) in next_buf.iter().enumerate() {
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
  if screen.is_alt_screen() {
    screen.ensure_alt_buf();
  }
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
    if hint.delta > 0 {
      screen.scroll_up_range(hint.top, hint.bottom, hint.delta.unsigned_abs());
    } else if hint.delta < 0 {
      screen.scroll_down_range(hint.top, hint.bottom, hint.delta.unsigned_abs());
    }
  }
  let rev = screen.next_gen();
  let cols = diff.cols;
  let rows_len = usize::from(diff.rows);
  let blank_rc = shared_blank_row(cols);
  let target_buf = screen.active_buf_mut();
  for patch in &diff.patch_li {
    let idx = usize::from(patch.row_idx);
    if idx >= rows_len {
      return Err(Error::InvalidFrame);
    }
    if patch.run_li.is_empty() && !patch.wrapped {
      target_buf.set_rc(idx, Rc::clone(&blank_rc));
    } else {
      let row = target_buf.row_mut(idx);
      fill_row_from_runs(row, &patch.run_li, cols, patch.wrapped, rev);
    }
  }
  screen.cursor.col = diff.cursor_col.min(diff.cols - 1);
  screen.cursor.row = diff.cursor_row.min(diff.rows - 1);
  screen.cursor.fg = diff.cursor_fg;
  screen.cursor.bg = diff.cursor_bg;
  screen.cursor.attr = diff.cursor_attr;
  screen.cursor.wrap_pending = false;
  Ok(())
}

#[inline]
fn dec_len_u16(v: u16) -> usize {
  if v >= 10_000 {
    5
  } else if v >= 1000 {
    4
  } else if v >= 100 {
    3
  } else if v >= 10 {
    2
  } else {
    1
  }
}

#[inline]
fn push_dec_u16(out: &mut Vec<u8>, mut v: u16) {
  let mut tmp = [0u8; 5];
  let mut idx = tmp.len();
  loop {
    idx -= 1;
    tmp[idx] = b'0' + (v % 10) as u8;
    v /= 10;
    if v == 0 {
      break;
    }
  }
  out.extend_from_slice(&tmp[idx..]);
}

#[inline]
fn push_dec_u8(out: &mut Vec<u8>, v: u8) {
  if v >= 100 {
    out.push(b'0' + v / 100);
    out.push(b'0' + (v / 10) % 10);
    out.push(b'0' + v % 10);
  } else if v >= 10 {
    out.push(b'0' + v / 10);
    out.push(b'0' + v % 10);
  } else {
    out.push(b'0' + v);
  }
}

#[inline]
fn push_cup(out: &mut Vec<u8>, row_1based: u16, col_1based: u16) {
  out.extend_from_slice(b"\x1b[");
  push_dec_u16(out, row_1based);
  if col_1based > 1 {
    out.push(b';');
    push_dec_u16(out, col_1based);
  }
  out.push(b'H');
}

fn push_move_cursor(
  out: &mut Vec<u8>,
  cur_x: &mut i32,
  cur_y: &mut i32,
  target_y: u16,
  target_x: u16,
) {
  let ty = i32::from(target_y);
  let tx = i32::from(target_x);
  if *cur_y == ty && *cur_x == tx {
    return;
  }
  if target_y == 0 && target_x == 0 {
    out.extend_from_slice(b"\x1b[H");
    *cur_y = 0;
    *cur_x = 0;
    return;
  }
  if *cur_y == ty && *cur_x >= 0 {
    if tx == 0 {
      out.push(b'\r');
      *cur_x = 0;
      return;
    }
    match tx.cmp(cur_x) {
      Ordering::Less if *cur_x - tx <= 3 => {
        let bs = (*cur_x - tx) as usize;
        out.resize(out.len() + bs, 0x08);
        *cur_x = tx;
        return;
      }
      Ordering::Greater => {
        let dx = (tx - *cur_x) as u16;
        let cuf_len = 3 + dec_len_u16(dx);
        let cup_len = 2
          + dec_len_u16(target_y + 1)
          + if target_x > 0 {
            1 + dec_len_u16(target_x + 1)
          } else {
            0
          }
          + 1;
        if cuf_len < cup_len {
          out.extend_from_slice(b"\x1b[");
          push_dec_u16(out, dx);
          out.push(b'C');
          *cur_x = tx;
          return;
        }
      }
      _ => {}
    }
  } else if *cur_y >= 0 && ty == *cur_y + 1 && tx == 0 {
    out.extend_from_slice(b"\r\n");
    *cur_y = ty;
    *cur_x = 0;
    return;
  }

  push_cup(out, target_y + 1, target_x + 1);
  *cur_y = ty;
  *cur_x = tx;
}

fn append_sgr_params(
  out: &mut Vec<u8>,
  eff: (u32, u32, u16),
  next: (u32, u32, u16),
  reset_all: bool,
  clear_selective: u16,
  clear_fg: bool,
  clear_bg: bool,
) {
  let (eff_fg, eff_bg, eff_attr) = eff;
  let (fg, bg, new_attr) = next;
  let mut first = true;
  let mut sep = |s: &mut Vec<u8>| {
    if first {
      first = false;
    } else {
      s.push(b';');
    }
  };
  if reset_all {
    sep(out);
    out.push(b'0');
  } else {
    let new_ul = attr::underline_style(new_attr);
    if (clear_selective & (attr::BOLD | attr::DIM)) != 0
      && (new_attr & (attr::BOLD | attr::DIM)) == 0
    {
      sep(out);
      out.extend_from_slice(b"22");
    }
    for (flag, code) in [
      (attr::ITALIC, b"23".as_slice()),
      (attr::BLINK, b"25".as_slice()),
      (attr::REVERSE, b"27".as_slice()),
      (attr::HIDDEN, b"28".as_slice()),
      (attr::STRIKE, b"29".as_slice()),
    ] {
      if (clear_selective & flag) != 0 {
        sep(out);
        out.extend_from_slice(code);
      }
    }
    // The caller may have already stripped the underline bits from `eff` (selective mode
    // zeroes them), so decide from `clear_selective`; relying on `eff_ul` left the whole
    // sequence empty and turned it into a plain `\x1b[m`, which resets the colors that the
    // following cells still assume are active.
    if (clear_selective & (attr::UNDERLINE | attr::UL_STYLE_MASK)) != 0 && new_ul == 0 {
      sep(out);
      out.extend_from_slice(b"24");
    }
    if clear_fg {
      sep(out);
      out.extend_from_slice(b"39");
    }
    if clear_bg {
      sep(out);
      out.extend_from_slice(b"49");
    }
  }

  let added = new_attr & !eff_attr;
  for (flag, code) in [
    (attr::BOLD, b'1'),
    (attr::DIM, b'2'),
    (attr::ITALIC, b'3'),
    (attr::BLINK, b'5'),
    (attr::REVERSE, b'7'),
    (attr::HIDDEN, b'8'),
    (attr::STRIKE, b'9'),
  ] {
    if (added & flag) != 0 {
      sep(out);
      out.push(code);
    }
  }
  let eff_ul = attr::underline_style(eff_attr);
  let new_ul = attr::underline_style(new_attr);
  if new_ul != eff_ul && new_ul != 0 {
    sep(out);
    if new_ul == attr::UL_SINGLE {
      out.push(b'4');
    } else {
      out.extend_from_slice(b"4:");
      push_dec_u8(out, new_ul);
    }
  }
  if fg != eff_fg && fg != 0 {
    let c = Color(fg);
    if let Some(idx) = c.as_indexed() {
      sep(out);
      if idx < 8 {
        push_dec_u8(out, 30 + idx);
      } else if idx < 16 {
        push_dec_u8(out, 82 + idx);
      } else {
        out.extend_from_slice(b"38;5;");
        push_dec_u8(out, idx);
      }
    } else if let Some((r, g, b)) = c.as_rgb() {
      sep(out);
      out.extend_from_slice(b"38;2;");
      push_dec_u8(out, r);
      out.push(b';');
      push_dec_u8(out, g);
      out.push(b';');
      push_dec_u8(out, b);
    }
  }
  if bg != eff_bg && bg != 0 {
    let c = Color(bg);
    if let Some(idx) = c.as_indexed() {
      sep(out);
      if idx < 8 {
        push_dec_u8(out, 40 + idx);
      } else if idx < 16 {
        push_dec_u8(out, 92 + idx);
      } else {
        out.extend_from_slice(b"48;5;");
        push_dec_u8(out, idx);
      }
    } else if let Some((r, g, b)) = c.as_rgb() {
      sep(out);
      out.extend_from_slice(b"48;2;");
      push_dec_u8(out, r);
      out.push(b';');
      push_dec_u8(out, g);
      out.push(b';');
      push_dec_u8(out, b);
    }
  }
}

fn push_sgr(out: &mut Vec<u8>, cur: (u32, u32, u16), next: (u32, u32, u16)) {
  if cur == next {
    return;
  }
  let (cur_fg, cur_bg, cur_attr) = cur;
  let (fg, bg, new_attr) = next;
  let cur_ul = attr::underline_style(cur_attr);
  let new_ul = attr::underline_style(new_attr);
  let ul_bits = attr::UNDERLINE | attr::UL_STYLE_MASK;
  let ul_cleared = cur_ul != 0 && new_ul == 0;
  let clear_mask = ((cur_attr & !new_attr) & !(attr::WIDE_CONT | ul_bits))
    | if ul_cleared { attr::UNDERLINE } else { 0 };
  let clear_fg = cur_fg != 0 && fg == 0;
  let clear_bg = cur_bg != 0 && bg == 0;

  if fg == 0 && bg == 0 && new_attr == 0 {
    out.extend_from_slice(b"\x1b[0m");
    return;
  }

  let must_reset =
    (clear_mask & (attr::BOLD | attr::DIM)) != 0 && (new_attr & (attr::BOLD | attr::DIM)) != 0;
  let kept_attr = (cur_attr & new_attr) & !if cur_ul != new_ul { ul_bits } else { 0 };

  out.extend_from_slice(b"\x1b[");
  if must_reset || (!clear_fg && !clear_bg && clear_mask == 0) {
    let eff = if must_reset {
      (0, 0, 0)
    } else {
      (cur_fg, cur_bg, kept_attr)
    };
    append_sgr_params(out, eff, next, must_reset, 0, false, false);
    out.push(b'm');
    return;
  }

  let start = out.len();
  append_sgr_params(out, (0, 0, 0), next, true, 0, false, false);
  let full_len = out.len() - start;

  let eff_sel = (
    if clear_fg { 0 } else { cur_fg },
    if clear_bg { 0 } else { cur_bg },
    kept_attr,
  );
  let sel_start = out.len();
  append_sgr_params(out, eff_sel, next, false, clear_mask, clear_fg, clear_bg);
  let sel_len = out.len() - sel_start;

  if sel_len < full_len && sel_len != 0 {
    out.copy_within(sel_start..sel_start + sel_len, start);
    out.truncate(start + sel_len);
  } else {
    out.truncate(start + full_len);
  }
  out.push(b'm');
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

  let sync_start = out.len();
  out.extend_from_slice(b"\x1b[?2026h");
  let body_start = out.len();

  let full_redraw = match prev {
    Some(p) => {
      p.cols != next.cols || p.rows != next.rows || p.is_alt_screen() != next.is_alt_screen()
    }
    None => true,
  };

  let mut cur_sgr = (0u32, 0u32, 0u16);
  let mut cur_x: i32 = -1;
  let mut cur_y: i32 = -1;
  let mut wrap_ready_row: Option<usize> = None;

  let next_buf = next.active_buf();
  let mut scroll_hint: Option<ScrollHint> = None;
  if full_redraw {
    out.extend_from_slice(b"\x1b[?25l\x1b[0m\x1b[H\x1b[2J");
    cur_x = 0;
    cur_y = 0;
  } else if let Some(p) = prev {
    let prev_buf = p.active_buf();
    if next_buf.len() >= 3
      && prev_buf
        .iter()
        .zip(next_buf.iter())
        .filter(|(pr, nr)| !rows_equal_rc(pr, nr))
        .take(2)
        .count()
        == 2
      && let Some(hint) = detect_scroll(prev_buf, next_buf)
    {
      push_sgr(out, cur_sgr, (0, 0, 0));
      cur_sgr = (0, 0, 0);
      let is_full = hint.top == 0 && hint.bottom == next.rows - 1;
      let shift = hint.delta.unsigned_abs();
      if is_full {
        out.extend_from_slice(b"\x1b[r");
        if hint.delta > 0 {
          push_cup(out, next.rows, 1);
          out.resize(out.len() + usize::from(shift), b'\n');
          cur_y = i32::from(next.rows - 1);
          cur_x = 0;
        } else {
          out.extend_from_slice(b"\x1b[");
          push_dec_u16(out, shift);
          out.push(b'T');
          cur_x = -1;
          cur_y = -1;
        }
      } else {
        out.extend_from_slice(b"\x1b[");
        push_dec_u16(out, hint.top + 1);
        out.push(b';');
        push_dec_u16(out, hint.bottom + 1);
        out.push(b'r');
        if hint.delta > 0 {
          push_cup(out, hint.bottom + 1, 1);
          out.resize(out.len() + usize::from(shift), b'\n');
        } else {
          push_cup(out, hint.top + 1, 1);
          for _ in 0..shift {
            out.extend_from_slice(b"\x1bM");
          }
        }
        out.extend_from_slice(b"\x1b[r");
        cur_x = -1;
        cur_y = -1;
      }
      scroll_hint = Some(hint);
    }
  }

  let cols = usize::from(next.cols);
  let autowrap = next.has_mode(term_mode::AUTOWRAP);

  for (r_idx, next_rc) in next_buf.iter().enumerate() {
    let (prev_row_opt, row_is_fresh_blank) = if full_redraw {
      (None, true)
    } else if let Some(hint) = scroll_hint {
      let prev_buf = prev.expect("scroll_hint requires prev").active_buf();
      scrolled_prev_row(prev_buf, r_idx, hint)
    } else {
      (prev.and_then(|p| p.active_buf().get_rc(r_idx)), false)
    };

    if let Some(pr) = prev_row_opt
      && rows_equal_rc(pr, next_rc)
    {
      // The real cursor is still parked at the end of the wrapped row, so the believed
      // position must be dropped before any later move is computed from it.
      if wrap_ready_row.take().is_some() {
        cur_x = -1;
        cur_y = -1;
      }
      continue;
    }

    let visible_end = usize::from(next_rc.occ).min(next_rc.cell_li.len());
    if row_is_fresh_blank && visible_end == 0 {
      if wrap_ready_row.take().is_some() {
        cur_x = -1;
        cur_y = -1;
      }
      continue;
    }
    let prev_non_blank_end = prev_row_opt.map_or(0, |pr| usize::from(pr.occ).min(pr.cell_li.len()));

    let mut c_idx = 0usize;
    while c_idx < visible_end {
      let cell = next_rc.cell_li[c_idx];
      if cell.is_wide_cont() {
        c_idx += 1;
        continue;
      }
      if cell.is_blank() {
        let mut blank_end = c_idx + 1;
        while blank_end < visible_end && next_rc.cell_li[blank_end].is_blank() {
          blank_end += 1;
        }
        if row_is_fresh_blank {
          c_idx = blank_end;
          continue;
        }
        let span = blank_end - c_idx;
        if span >= 4 {
          let any_prev_dirty = prev_row_opt.is_none_or(|pr| {
            c_idx < usize::from(pr.occ)
              && pr.cell_li[c_idx..blank_end].iter().any(|c| !c.is_blank())
          });
          if any_prev_dirty {
            if wrap_ready_row.take().is_some() {
              cur_x = -1;
              cur_y = -1;
            }
            push_move_cursor(out, &mut cur_x, &mut cur_y, r_idx as u16, c_idx as u16);
            push_sgr(out, cur_sgr, (0, 0, 0));
            cur_sgr = (0, 0, 0);
            out.extend_from_slice(b"\x1b[");
            push_dec_u16(out, span as u16);
            out.push(b'X');
          }
          c_idx = blank_end;
          continue;
        }
      }
      if let Some(pr) = prev_row_opt
        && pr.cell_li.get(c_idx) == Some(&cell)
      {
        c_idx += if cell.width == 2 { 2 } else { 1 };
        continue;
      }

      // A pending wrap from the previous row only materialises once a printable character lands
      // in column 0; anything else (a skipped first cell, a later column) leaves the real cursor
      // at the end of the previous row, where relative CUF/CUB moves would paint the wrong line.
      let consumes_pending_wrap = r_idx > 0 && wrap_ready_row == Some(r_idx - 1) && c_idx == 0;
      if wrap_ready_row.take().is_some() && !consumes_pending_wrap {
        cur_x = -1;
        cur_y = -1;
      }
      if !consumes_pending_wrap {
        push_move_cursor(out, &mut cur_x, &mut cur_y, r_idx as u16, c_idx as u16);
      }

      let next_sgr = (cell.fg, cell.bg, cell.attr & !attr::WIDE_CONT);
      push_sgr(out, cur_sgr, next_sgr);
      cur_sgr = next_sgr;
      let mut enc = [0u8; 4];
      out.extend_from_slice(cell.ch.encode_utf8(&mut enc).as_bytes());
      let step = if cell.width == 2 { 2 } else { 1 };
      c_idx += step;
      if c_idx >= cols {
        if next_rc.wrapped && autowrap {
          wrap_ready_row = Some(r_idx);
          cur_y = r_idx as i32 + 1;
          cur_x = 0;
        } else {
          cur_x = -1;
          cur_y = -1;
        }
      } else {
        cur_y = r_idx as i32;
        cur_x = c_idx as i32;
      }
    }

    if visible_end < cols && !row_is_fresh_blank && prev_non_blank_end > visible_end {
      if wrap_ready_row.take().is_some() {
        cur_x = -1;
        cur_y = -1;
      }
      push_move_cursor(
        out,
        &mut cur_x,
        &mut cur_y,
        r_idx as u16,
        visible_end as u16,
      );
      push_sgr(out, cur_sgr, (0, 0, 0));
      cur_sgr = (0, 0, 0);
      out.extend_from_slice(b"\x1b[K");
    }
  }

  let cursor_moved = full_redraw
    || prev.is_none_or(|p| p.cursor.row != next.cursor.row || p.cursor.col != next.cursor.col)
    || (cur_x >= 0 && (cur_x != i32::from(next.cursor.col) || cur_y != i32::from(next.cursor.row)));

  // Sync modes (app_cursor, app_keypad, bracketed paste, focus, mouse, kbd, cursor style).
  let prev_mode = prev.map_or(0, |p| p.mode);
  let prev_mouse = prev.map_or(0, |p| p.mouse_mode);
  if full_redraw || (prev_mode & term_mode::APP_CURSOR) != (next.mode & term_mode::APP_CURSOR) {
    out.extend_from_slice(if next.has_mode(term_mode::APP_CURSOR) {
      b"\x1b[?1h"
    } else {
      b"\x1b[?1l"
    });
  }
  if full_redraw || (prev_mode & term_mode::APP_KEYPAD) != (next.mode & term_mode::APP_KEYPAD) {
    out.extend_from_slice(if next.has_mode(term_mode::APP_KEYPAD) {
      b"\x1b="
    } else {
      b"\x1b>"
    });
  }
  if full_redraw
    || (prev_mode & term_mode::BRACKETED_PASTE) != (next.mode & term_mode::BRACKETED_PASTE)
  {
    out.extend_from_slice(if next.has_mode(term_mode::BRACKETED_PASTE) {
      b"\x1b[?2004h"
    } else {
      b"\x1b[?2004l"
    });
  }
  if full_redraw || (prev_mode & term_mode::FOCUS_EVENT) != (next.mode & term_mode::FOCUS_EVENT) {
    out.extend_from_slice(if next.has_mode(term_mode::FOCUS_EVENT) {
      b"\x1b[?1004h"
    } else {
      b"\x1b[?1004l"
    });
  }
  if full_redraw
    || prev_mouse != next.mouse_mode
    || (prev_mode & term_mode::SGR_MOUSE) != (next.mode & term_mode::SGR_MOUSE)
  {
    if next.mouse_mode == 0 {
      out.extend_from_slice(b"\x1b[?1003l\x1b[?1002l\x1b[?1000l\x1b[?1006l");
    } else {
      if prev_mouse != 0 && prev_mouse != next.mouse_mode {
        out.extend_from_slice(b"\x1b[?");
        push_dec_u16(out, prev_mouse);
        out.push(b'l');
      }
      out.extend_from_slice(b"\x1b[?");
      push_dec_u16(out, next.mouse_mode);
      out.push(b'h');
      out.extend_from_slice(if next.has_mode(term_mode::SGR_MOUSE) {
        b"\x1b[?1006h"
      } else {
        b"\x1b[?1006l"
      });
    }
  }
  let prev_kbd = prev.map_or(0, Screen::kbd_flags);
  let next_kbd = next.kbd_flags();
  if prev_kbd != next_kbd || (full_redraw && next_kbd != 0) {
    out.extend_from_slice(b"\x1b[=");
    push_dec_u16(out, next_kbd);
    out.extend_from_slice(b";1u");
  }
  let prev_mok = prev.map_or(0, |p| p.modify_other_keys);
  if prev_mok != next.modify_other_keys || (full_redraw && next.modify_other_keys != 0) {
    out.extend_from_slice(b"\x1b[>4;");
    push_dec_u8(out, next.modify_other_keys);
    out.push(b'm');
  }
  let prev_cs = prev.map_or(0, |p| p.cursor_style);
  if prev_cs != next.cursor_style || (full_redraw && next.cursor_style != 0) {
    out.extend_from_slice(b"\x1b[");
    push_dec_u8(out, next.cursor_style);
    out.extend_from_slice(b" q");
  }

  if cursor_moved {
    push_move_cursor(
      out,
      &mut cur_x,
      &mut cur_y,
      next.cursor.row,
      next.cursor.col,
    );
  }
  if full_redraw
    || (prev_mode & term_mode::CURSOR_VISIBLE) != (next.mode & term_mode::CURSOR_VISIBLE)
  {
    out.extend_from_slice(if next.has_mode(term_mode::CURSOR_VISIBLE) {
      b"\x1b[?25h"
    } else {
      b"\x1b[?25l"
    });
  }
  push_sgr(out, cur_sgr, (0, 0, 0));

  if out.len() == body_start {
    out.truncate(sync_start);
  } else {
    out.extend_from_slice(b"\x1b[?2026l");
  }
}
