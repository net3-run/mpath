use std::{cmp::Ordering, rc::Rc};

use ihash::{HashMap, HashMapExt};
use mpath_codec::{Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer};

use crate::{
  bufencode::{ENCODE_BUF_MIN, encode_buf_with, push_u16_dec},
  cell::{Cell, Color, Row, attr, shared_blank_row},
  error::{Error, Result},
  grapheme::{RowExtra, is_cluster_extend_parts, upgrades_width},
  grid::{MAX_OSC_QUEUE, RowBuf, Screen, term_mode, width_bucket},
  style::{Style, StyleTable},
};

const MAX_ROW_RUN: usize = 4096;

const MAX_PATCH_ROW: usize = 2048;
const MAX_OSC_BATCH: usize = 16;
const MAX_OSC_ITEM_LEN: usize = 128 * 1024;
const STACK_SCROLL_ROW_CNT: usize = 256;

const HDR_FULL: u16 = 1 << 0;
const HDR_CURSOR_POS: u16 = 1 << 1;
const HDR_CURSOR_STYLE: u16 = 1 << 2;
const HDR_MODES: u16 = 1 << 3;
const HDR_BELL: u16 = 1 << 4;
const HDR_TITLE: u16 = 1 << 5;
const HDR_OSC: u16 = 1 << 6;
const HDR_SCROLL: u16 = 1 << 7;
const HDR_ROWS: u16 = 1 << 8;
const HDR_WRAP_PENDING: u16 = 1 << 9;

const ROW_BLANK: u8 = 1 << 0;
const ROW_WRAPPED: u8 = 1 << 1;
const ROW_SPARSE: u8 = 1 << 2;
const ROW_CLEAR_TAIL: u8 = 1 << 3;

const RUN_TEXT: u8 = 1 << 7;
const RUN_FG: u8 = 1 << 6;
const RUN_BG: u8 = 1 << 5;
const RUN_ATTR: u8 = 1 << 4;
const RUN_UL: u8 = 1 << 3;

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

#[inline]
fn cell_equal_with(
  a: Cell,
  a_tab: &StyleTable,
  b: Cell,
  b_tab: &StyleTable,
  same_tab: bool,
) -> bool {
  if same_tab {
    a == b
  } else {
    a.ch == b.ch && a.attr == b.attr && a_tab.get(a.style_id) == b_tab.get(b.style_id)
  }
}

#[inline]
fn row_equal_rc(a: &Rc<Row>, b: &Rc<Row>) -> bool {
  Rc::ptr_eq(a, b)
    || (a.occ == b.occ
      && a.wrapped == b.wrapped
      && a.cell_li.len() == b.cell_li.len()
      && a.fingerprint() == b.fingerprint()
      && **a == **b)
}

fn row_equal_with(
  a: &Rc<Row>,
  a_tab: &StyleTable,
  b: &Rc<Row>,
  b_tab: &StyleTable,
  same_tab: bool,
) -> bool {
  if same_tab {
    return row_equal_rc(a, b);
  }
  if a.occ != b.occ
    || a.wrapped != b.wrapped
    || a.cell_li.len() != b.cell_li.len()
    || a.extra != b.extra
  {
    return false;
  }
  a.cell_li[..usize::from(a.occ)]
    .iter()
    .zip(&b.cell_li[..usize::from(b.occ)])
    .all(|(&ca, &cb)| cell_equal_with(ca, a_tab, cb, b_tab, false))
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
  let mut stack_vote_li = [0u16; STACK_SCROLL_ROW_CNT * 2];
  let mut heap_vote_li;
  let vote_li: &mut [u16] = if vote_len <= stack_vote_li.len() {
    &mut stack_vote_li[..vote_len]
  } else {
    heap_vote_li = vec![0u16; vote_len];
    &mut heap_vote_li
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
        vote_li[idx] = vote_li[idx].saturating_add(1);
      }
    }
  }

  let mut best_vote_cnt = 0u16;
  let mut best_delta = 0i32;
  for (idx, &cnt) in vote_li.iter().enumerate() {
    if cnt == 0 {
      continue;
    }
    let delta = idx as i32 - max_delta as i32;
    if delta == 0 {
      continue;
    }
    if cnt > best_vote_cnt || (cnt == best_vote_cnt && delta.abs() < best_delta.abs()) {
      best_vote_cnt = cnt;
      best_delta = delta;
    }
  }
  if best_vote_cnt == 0 || best_delta == 0 {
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
      if !next_rc.is_blank_cells() && row_equal_rc(prev.row_rc(r + shift), next_rc) {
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
      if !next_rc.is_blank_cells() && row_equal_rc(prev.row_rc(r - shift), next_rc) {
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
    .rfind(|&r| !next.row(r).is_blank_cells() && row_equal_rc(prev.row_rc(r), next.row_rc(r)))
    .map_or(0, |r| r + 1);
  let fixed_bot_start = ((raw_bottom + 1)..n)
    .find(|&r| !next.row(r).is_blank_cells() && row_equal_rc(prev.row_rc(r), next.row_rc(r)))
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
    if !row_equal_rc(prev.row_rc(r), next_rc) {
      no_scroll_dirty += 1;
    }
    let unchanged_after = match scrolled_prev_row(prev, r, hint) {
      (Some(pr), _) => row_equal_rc(pr, next_rc),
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
  cell_li: &[Cell],
  extra: Option<&RowExtra>,
  start: usize,
  end: usize,
  tab: &StyleTable,
  w: &mut Writer<'_>,
) -> CodecResult<()> {
  let cnt_pos = w.reserve(2)?;
  let mut run_cnt = 0u16;
  let mut idx = start;
  while idx < end {
    let first = cell_li[idx];
    if first.is_wide_cont() {
      idx += 1;
      continue;
    }
    let style = tab.get(first.style_id);
    let fg = style.fg;
    let bg = style.bg;
    let ul = style.ul;
    let run_attr = first.attr & !(attr::WIDE_CONT | attr::WIDE | attr::HAS_GRAPHEME);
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
    if ul != 0 {
      style_bits |= RUN_UL;
    }

    if first.ch == ' ' && first.width() == 1 {
      let mut cnt = 1usize;
      while idx + cnt < end {
        let c = cell_li[idx + cnt];
        if c.ch == ' ' && c.width() == 1 && c.style_id == first.style_id && c.attr == first.attr {
          cnt += 1;
        } else {
          break;
        }
      }
      w.u8(style_bits)?;
      w.varint(cnt as u64)?;
      write_compact_color(w, fg)?;
      write_compact_color(w, bg)?;
      write_compact_color(w, ul)?;
      if run_attr != 0 {
        w.u16_be(run_attr)?;
      }
      idx += cnt;
    } else {
      let mut scan = idx;
      let mut utf8_len = 0usize;
      while scan < end {
        let c = cell_li[scan];
        if c.is_wide_cont() {
          scan += 1;
          continue;
        }
        if c.ch == ' ' && c.width() == 1 {
          break;
        }
        if c.style_id == first.style_id
          && (c.attr & !(attr::WIDE_CONT | attr::WIDE | attr::HAS_GRAPHEME)) == run_attr
        {
          utf8_len += c.ch.len_utf8();
          if let Some(gr) = extra.and_then(|e| e.get(scan as u16)) {
            utf8_len += gr.len();
          }
          scan += if c.width() == 2 { 2 } else { 1 };
        } else {
          break;
        }
      }
      w.u8(RUN_TEXT | style_bits)?;
      write_compact_color(w, fg)?;
      write_compact_color(w, bg)?;
      write_compact_color(w, ul)?;
      if run_attr != 0 {
        w.u16_be(run_attr)?;
      }
      w.varint(utf8_len as u64)?;
      let mut enc = [0u8; 4];
      while idx < scan {
        let c = cell_li[idx];
        if c.is_wide_cont() {
          idx += 1;
          continue;
        }
        w.buf(c.ch.encode_utf8(&mut enc).as_bytes())?;
        if let Some(gr) = extra.and_then(|e| e.get(idx as u16)) {
          w.buf(gr.as_bytes())?;
        }
        idx += if c.width() == 2 { 2 } else { 1 };
      }
    }
    run_cnt = run_cnt.saturating_add(1);
  }
  w.fill_u16_be(cnt_pos, run_cnt)?;
  Ok(())
}

fn encode_sparse_spans(
  prev: &Row,
  next: &Row,
  tab: &StyleTable,
  w: &mut Writer<'_>,
) -> CodecResult<usize> {
  debug_assert!(!prev.has_extra() && !next.has_extra());
  let limit = usize::from(next.occ).min(next.cell_li.len());
  let prev_cell_li = &prev.cell_li;
  let next_cell_li = &next.cell_li;
  let span_cnt_pos = w.reserve(2)?;
  let mut span_cnt = 0u16;
  let mut c = 0usize;

  while c < limit {
    if prev_cell_li.get(c) == Some(&next_cell_li[c]) {
      c += 1;
      continue;
    }
    let mut start = c;
    if next_cell_li[start].is_wide_cont() && start > 0 {
      start -= 1;
    }
    let mut end = start;
    while end < limit {
      if prev_cell_li.get(end) != Some(&next_cell_li[end]) {
        let step = if next_cell_li[end].width() == 2 { 2 } else { 1 };
        end = (end + step).min(limit);
      } else {
        // Coalesce tiny unchanged gaps up to 3 cells so sparse headers stay minimal.
        let gap_end = (end + 3).min(limit);
        if let Some(next_diff) =
          (end..gap_end).find(|&k| prev_cell_li.get(k) != Some(&next_cell_li[k]))
        {
          end = next_diff;
        } else {
          break;
        }
      }
    }
    w.varint(start as u64)?;
    encode_cell_span_runs(next_cell_li, next.extra.as_deref(), start, end, tab, w)?;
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
  tab: &StyleTable,
  same_tab: bool,
  w: &mut Writer<'_>,
) -> CodecResult<()> {
  w.varint(u64::from(row_idx))?;
  if next_row.is_blank_cells() {
    w.u8(ROW_BLANK)?;
    return Ok(());
  }
  let base_flags = if next_row.wrapped { ROW_WRAPPED } else { 0 };
  if same_tab
    && let Some(prev) = prev_opt
    && prev.cell_li.len() == next_row.cell_li.len()
    && !prev.has_extra()
    && !next_row.has_extra()
  {
    let checkpoint = w.position();
    let clear_tail = next_row.occ < prev.occ;
    let flags = base_flags | ROW_SPARSE | if clear_tail { ROW_CLEAR_TAIL } else { 0 };
    w.u8(flags)?;
    if clear_tail {
      w.varint(u64::from(next_row.occ))?;
    }
    encode_sparse_spans(prev, next_row, tab, w)?;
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
  encode_cell_span_runs(&next_row.cell_li, next_row.extra.as_deref(), 0, occ, tab, w)
}

fn apply_span_runs(
  row: &mut Row,
  mut col: usize,
  cols: usize,
  tab: &mut StyleTable,
  r: &mut Reader<'_>,
) -> Result<()> {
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
      let ul = read_compact_color(r, (tag & RUN_UL) != 0)?;
      let cell_attr = if (tag & RUN_ATTR) != 0 {
        r.u16_be()?
      } else {
        0
      };
      let sid = tab.intern(Style { fg, bg, ul });
      let cell = Cell::blank_with(sid, cell_attr);
      let end = col.saturating_add(cnt).min(cols);
      if col < end {
        row.cell_li[col..end].fill(cell);
        row.clear_gr_range(col, end);
        col = end;
      }
    } else {
      let fg = read_compact_color(r, (tag & RUN_FG) != 0)?;
      let bg = read_compact_color(r, (tag & RUN_BG) != 0)?;
      let ul = read_compact_color(r, (tag & RUN_UL) != 0)?;
      let cell_attr = if (tag & RUN_ATTR) != 0 {
        r.u16_be()?
      } else {
        0
      };
      let sid = tab.intern(Style { fg, bg, ul });
      let byte_len = usize::try_from(r.varint()?).map_err(|_| Error::InvalidFrame)?;
      if byte_len > MAX_OSC_ITEM_LEN {
        return Err(Error::InvalidFrame);
      }
      let raw = r.take(byte_len)?;
      let text = str::from_utf8(raw).map_err(|_| Error::InvalidFrame)?;
      let mut head: Option<usize> = None;
      for ch in text.chars() {
        if let Some(h) = head {
          let (base, wide) = {
            let cell = row.cell_li[h];
            (cell.ch, cell.width())
          };
          let extra = row.gr_at(h as u16).unwrap_or("");
          if is_cluster_extend_parts(ch, base, extra) {
            row.push_gr(h as u16, ch);
            if upgrades_width(ch, base) && wide == 1 && h + 1 < cols {
              let attr_bits = row.cell_li[h].attr | attr::WIDE | attr::HAS_GRAPHEME;
              row.cell_li[h].attr = attr_bits;
              row.clear_gr((h + 1) as u16);
              row.cell_li[h + 1] = Cell::wide_cont(sid, attr_bits);
              col = col.max(h + 2);
            }
            continue;
          }
        }
        if col >= cols {
          break;
        }
        let w = usize::from(width_bucket(ch));
        if w >= 2 && col + 1 < cols {
          row.set_wide_pair(
            col,
            Cell::wide(ch, sid, cell_attr),
            Cell::wide_cont(sid, cell_attr),
          );
          head = Some(col);
          col += 2;
        } else {
          row.set_cell(col, Cell::new(ch, sid, cell_attr));
          head = Some(col);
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
  if next.cursor.wrap_pending {
    hdr_flags |= HDR_WRAP_PENDING;
  }
  if full
    || base.is_none_or(|p| {
      p.cursor.col != next.cursor.col
        || p.cursor.row != next.cursor.row
        || p.cursor.wrap_pending != next.cursor.wrap_pending
    })
  {
    hdr_flags |= HDR_CURSOR_POS;
  }
  if full
    || base.is_none_or(|p| {
      p.cursor.fg != next.cursor.fg
        || p.cursor.bg != next.cursor.bg
        || p.cursor.ul != next.cursor.ul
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

  let same_tab = !full && base.is_some_and(|p| p.style_tab.is_prefix_of(&next.style_tab));
  let scroll_opt = if same_tab && let Some(prev) = base {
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
    w.u32_be(next.cursor.ul)?;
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
  let row_cnt_pos = w.reserve(2)?;
  let mut patch_cnt = 0u16;

  if full {
    for (idx, row_rc) in next_buf.iter().enumerate() {
      if !row_rc.is_blank_cells() {
        encode_row_streaming(idx as u16, None, row_rc, &next.style_tab, same_tab, w)?;
        patch_cnt = patch_cnt.saturating_add(1);
      }
    }
  } else if let Some(prev) = base {
    let prev_buf = prev.active_buf();
    if let Some(hint) = scroll_opt {
      for (idx, next_rc) in next_buf.iter().enumerate() {
        let (prev_opt, is_fresh_blank) = scrolled_prev_row(prev_buf, idx, hint);
        let unchanged = match prev_opt {
          Some(pr) => row_equal_with(pr, &prev.style_tab, next_rc, &next.style_tab, same_tab),
          None => is_fresh_blank && next_rc.is_blank_cells(),
        };
        if !unchanged {
          encode_row_streaming(
            idx as u16,
            prev_opt.map(AsRef::as_ref),
            next_rc,
            &next.style_tab,
            same_tab,
            w,
          )?;
          patch_cnt = patch_cnt.saturating_add(1);
        }
      }
    } else {
      for (idx, (prev_rc, next_rc)) in prev_buf.iter().zip(next_buf.iter()).enumerate() {
        if !row_equal_with(prev_rc, &prev.style_tab, next_rc, &next.style_tab, same_tab) {
          encode_row_streaming(
            idx as u16,
            Some(prev_rc),
            next_rc,
            &next.style_tab,
            same_tab,
            w,
          )?;
          patch_cnt = patch_cnt.saturating_add(1);
        }
      }
    }
  }

  if patch_cnt > 0 {
    hdr_flags |= HDR_ROWS;
    w.fill_u16_be(hdr_pos, hdr_flags)?;
    w.fill_u16_be(row_cnt_pos, patch_cnt)?;
  } else {
    w.rewind(row_cnt_pos);
  }
  Ok(())
}

/// Encodes `next` relative to `base` into `buf`, which is reused across calls.
///
/// This is the pair the session actually runs (`encode_diff_into` / `decode_apply_diff`); benches
/// and tests should measure this so they never drift onto a code path production does not use.
pub fn encode_diff_to_vec(
  base: Option<&Screen>,
  next: &Screen,
  buf: &mut Vec<u8>,
) -> CodecResult<()> {
  encode_buf_with(buf, ENCODE_BUF_MIN, |w| encode_diff_into(base, next, w))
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
    screen.cursor.ul = r.u32_be()?;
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
    screen.title = String::decode(r)?;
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
    let max_row = rows - 1;
    let top = hint.top.min(max_row);
    let bottom = hint.bottom.min(max_row);
    if top <= bottom && hint.delta != 0 {
      let span = usize::from(bottom - top + 1);
      let shift = usize::from(hint.delta.unsigned_abs()).min(span);
      let rev = screen.next_gen();
      // Match encoder `next_rc.is_blank_cells()` assumption regardless of active `cursor.bg`.
      let buf = screen.active_buf_mut();
      if hint.delta > 0 {
        buf.scroll_up(
          usize::from(top),
          usize::from(bottom),
          shift,
          cols,
          Cell::BLANK,
          rev,
        );
      } else {
        buf.scroll_down(
          usize::from(top),
          usize::from(bottom),
          shift,
          cols,
          Cell::BLANK,
          rev,
        );
      }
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
    let row_cnt = usize::from(rows);
    let col_cnt = usize::from(cols);
    let rev = screen.next_gen();
    let blank_rc = shared_blank_row(cols);
    let (buf, table) = screen.buf_and_style();
    for _ in 0..patch_cnt {
      let row_idx = usize::try_from(r.varint()?).map_err(|_| Error::InvalidFrame)?;
      if row_idx >= row_cnt {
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
              .min(col_cnt),
          )
        } else {
          None
        };
        let span_cnt = usize::from(r.u16_be()?);
        if span_cnt > col_cnt {
          return Err(Error::InvalidFrame);
        }
        let row = buf.row_mut(row_idx);
        if let Some(tail_start) = new_occ {
          let prev_occ = usize::from(row.occ).min(col_cnt);
          if tail_start < prev_occ {
            row.cell_li[tail_start..prev_occ].fill(Cell::BLANK);
            row.clear_gr_range(tail_start, prev_occ);
          }
        }
        for _ in 0..span_cnt {
          let start = usize::try_from(r.varint()?)
            .map_err(|_| Error::InvalidFrame)?
            .min(col_cnt);
          apply_span_runs(row, start, col_cnt, table, r)?;
        }
        row.wrapped = wrapped;
        row.recompute_occ();
        row.mark_dirty(rev);
      } else {
        let row = buf.row_mut(row_idx);
        row.cell_li.fill(Cell::BLANK);
        row.extra = None;
        apply_span_runs(row, 0, col_cnt, table, r)?;
        row.wrapped = wrapped;
        row.recompute_occ();
        row.mark_dirty(rev);
      }
    }
  }
  screen.cursor.wrap_pending = (hdr_flags & HDR_WRAP_PENDING) != 0;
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
fn push_dec_u8(out: &mut Vec<u8>, v: u8) {
  push_u16_dec(out, u16::from(v));
}

#[inline]
fn forget_wrap(cur_x: &mut i32, cur_y: &mut i32, wrap_ready_row: &mut Option<usize>) {
  if wrap_ready_row.take().is_some() {
    *cur_x = -1;
    *cur_y = -1;
  }
}

#[inline]
fn push_cup(out: &mut Vec<u8>, row_1based: u16, col_1based: u16) {
  out.extend_from_slice(b"\x1b[");
  push_u16_dec(out, row_1based);
  if col_1based > 1 {
    out.push(b';');
    push_u16_dec(out, col_1based);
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
          push_u16_dec(out, dx);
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

#[derive(Clone, Copy, Default)]
struct SgrClear {
  attr: u16,
  fg: bool,
  bg: bool,
  ul: bool,
}

fn append_sgr_param_li(
  out: &mut Vec<u8>,
  eff: (u32, u32, u32, u16),
  next: (u32, u32, u32, u16),
  reset_all: bool,
  clear: SgrClear,
) {
  let (eff_fg, eff_bg, eff_ul_color, eff_attr) = eff;
  let (fg, bg, ul_color, new_attr) = next;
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
    if (clear.attr & (attr::BOLD | attr::DIM)) != 0 && (new_attr & (attr::BOLD | attr::DIM)) == 0 {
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
      if (clear.attr & flag) != 0 {
        sep(out);
        out.extend_from_slice(code);
      }
    }
    // The caller may have already stripped the underline bits from `eff` (selective mode
    // zeroes them), so decide from `clear_selective`; relying on `eff_ul` left the whole
    // sequence empty and turned it into a plain `\x1b[m`, which resets the colors that the
    // following cells still assume are active.
    if (clear.attr & (attr::UNDERLINE | attr::UL_STYLE_MASK)) != 0 && new_ul == 0 {
      sep(out);
      out.extend_from_slice(b"24");
    }
    if clear.fg {
      sep(out);
      out.extend_from_slice(b"39");
    }
    if clear.bg {
      sep(out);
      out.extend_from_slice(b"49");
    }
    if clear.ul {
      sep(out);
      out.extend_from_slice(b"59");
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
  if ul_color != eff_ul_color && ul_color != 0 {
    let c = Color(ul_color);
    if let Some(idx) = c.as_indexed() {
      sep(out);
      out.extend_from_slice(b"58;5;");
      push_dec_u8(out, idx);
    } else if let Some((r, g, b)) = c.as_rgb() {
      sep(out);
      out.extend_from_slice(b"58;2;");
      push_dec_u8(out, r);
      out.push(b';');
      push_dec_u8(out, g);
      out.push(b';');
      push_dec_u8(out, b);
    }
  }
}

fn push_sgr(out: &mut Vec<u8>, cur: (u32, u32, u32, u16), next: (u32, u32, u32, u16)) {
  if cur == next {
    return;
  }
  let (cur_fg, cur_bg, cur_ul_color, cur_attr) = cur;
  let (fg, bg, ul_color, new_attr) = next;
  let cur_ul = attr::underline_style(cur_attr);
  let new_ul = attr::underline_style(new_attr);
  let ul_bits = attr::UNDERLINE | attr::UL_STYLE_MASK;
  let ul_cleared = cur_ul != 0 && new_ul == 0;
  let clear_mask = ((cur_attr & !new_attr) & !(attr::WIDE_CONT | ul_bits))
    | if ul_cleared { attr::UNDERLINE } else { 0 };
  let clear_fg = cur_fg != 0 && fg == 0;
  let clear_bg = cur_bg != 0 && bg == 0;
  let clear_ul = cur_ul_color != 0 && ul_color == 0;

  if fg == 0 && bg == 0 && ul_color == 0 && new_attr == 0 {
    out.extend_from_slice(b"\x1b[0m");
    return;
  }

  let must_reset =
    (clear_mask & (attr::BOLD | attr::DIM)) != 0 && (new_attr & (attr::BOLD | attr::DIM)) != 0;
  let kept_attr = (cur_attr & new_attr) & !if cur_ul != new_ul { ul_bits } else { 0 };

  out.extend_from_slice(b"\x1b[");
  if must_reset || (!clear_fg && !clear_bg && !clear_ul && clear_mask == 0) {
    let eff = if must_reset {
      (0, 0, 0, 0)
    } else {
      (cur_fg, cur_bg, cur_ul_color, kept_attr)
    };
    append_sgr_param_li(out, eff, next, must_reset, SgrClear::default());
    out.push(b'm');
    return;
  }

  let start = out.len();
  append_sgr_param_li(out, (0, 0, 0, 0), next, true, SgrClear::default());
  let full_len = out.len() - start;

  let eff_sel = (
    if clear_fg { 0 } else { cur_fg },
    if clear_bg { 0 } else { cur_bg },
    if clear_ul { 0 } else { cur_ul_color },
    kept_attr,
  );
  let sel_start = out.len();
  append_sgr_param_li(
    out,
    eff_sel,
    next,
    false,
    SgrClear {
      attr: clear_mask,
      fg: clear_fg,
      bg: clear_bg,
      ul: clear_ul,
    },
  );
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
  let mut osc_emitted = false;
  for (seq, raw) in &next.osc_li {
    if *seq > prev_osc_seq {
      out.extend_from_slice(b"\x1b]");
      out.extend_from_slice(raw);
      out.push(0x07);
      osc_emitted = true;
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
  let same_tab = !full_redraw && prev.is_some_and(|p| p.style_tab.is_prefix_of(&next.style_tab));

  let mut cur_sgr = (0u32, 0u32, 0u32, 0u16);
  // The previous frame ended by parking the cursor on `prev.cursor`, so an incremental frame can
  // start from there instead of paying a CUP before the first changed cell (typing is a run of
  // one-cell frames right where the cursor already is).
  // Re-anchor explicitly via `CUP` whenever an out-of-band passthrough OSC ran or `prev.cursor`
  // is outside `[0..cols, 0..rows)` / pending wrap.
  let (mut cur_x, mut cur_y): (i32, i32) = match prev.filter(|p| {
    !full_redraw
      && !osc_emitted
      && !p.cursor.wrap_pending
      && p.cursor.col < p.cols
      && p.cursor.row < p.rows
  }) {
    Some(p) => (i32::from(p.cursor.col), i32::from(p.cursor.row)),
    None => (-1, -1),
  };
  let mut wrap_ready_row: Option<usize> = None;

  let next_buf = next.active_buf();
  let mut scroll_hint: Option<ScrollHint> = None;
  if full_redraw {
    out.extend_from_slice(b"\x1b[?25l\x1b[0m\x1b[H\x1b[2J");
    cur_x = 0;
    cur_y = 0;
  } else if same_tab && let Some(p) = prev {
    let prev_buf = p.active_buf();
    if next_buf.len() >= 3
      && prev_buf
        .iter()
        .zip(next_buf.iter())
        .filter(|(pr, nr)| !row_equal_rc(pr, nr))
        .take(2)
        .count()
        == 2
      && let Some(hint) = detect_scroll(prev_buf, next_buf)
    {
      push_sgr(out, cur_sgr, (0, 0, 0, 0));
      cur_sgr = (0, 0, 0, 0);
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
          push_u16_dec(out, shift);
          out.push(b'T');
          cur_x = -1;
          cur_y = -1;
        }
      } else {
        out.extend_from_slice(b"\x1b[");
        push_u16_dec(out, hint.top + 1);
        out.push(b';');
        push_u16_dec(out, hint.bottom + 1);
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

    if let Some(p) = prev
      && let Some(pr) = prev_row_opt
      && row_equal_with(pr, &p.style_tab, next_rc, &next.style_tab, same_tab)
    {
      // The real cursor is still parked at the end of the wrapped row, so the believed
      // position must be dropped before any later move is computed from it.
      forget_wrap(&mut cur_x, &mut cur_y, &mut wrap_ready_row);
      continue;
    }

    let visible_end = usize::from(next_rc.occ).min(next_rc.cell_li.len());
    if row_is_fresh_blank && visible_end == 0 {
      forget_wrap(&mut cur_x, &mut cur_y, &mut wrap_ready_row);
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
            forget_wrap(&mut cur_x, &mut cur_y, &mut wrap_ready_row);
            push_move_cursor(out, &mut cur_x, &mut cur_y, r_idx as u16, c_idx as u16);
            push_sgr(out, cur_sgr, (0, 0, 0, 0));
            cur_sgr = (0, 0, 0, 0);
            out.extend_from_slice(b"\x1b[");
            push_u16_dec(out, span as u16);
            out.push(b'X');
          }
          c_idx = blank_end;
          continue;
        }
      }
      if let Some(p) = prev
        && let Some(pr) = prev_row_opt
        && let Some(&prev_cell) = pr.cell_li.get(c_idx)
        && cell_equal_with(prev_cell, &p.style_tab, cell, &next.style_tab, same_tab)
        && (!cell.has_grapheme() || pr.gr_at(c_idx as u16) == next_rc.gr_at(c_idx as u16))
      {
        c_idx += if cell.width() == 2 { 2 } else { 1 };
        continue;
      }

      // A pending wrap from the previous row only materialises once a printable character lands
      // in column 0; anything else (a skipped first cell, a later column) leaves the real cursor
      // at the end of the previous row, where relative CUF/CUB moves would paint the wrong line.
      let consumes_pending_wrap = r_idx > 0 && wrap_ready_row == Some(r_idx - 1) && c_idx == 0;
      if !consumes_pending_wrap {
        forget_wrap(&mut cur_x, &mut cur_y, &mut wrap_ready_row);
      } else {
        wrap_ready_row = None;
      }
      if !consumes_pending_wrap {
        push_move_cursor(out, &mut cur_x, &mut cur_y, r_idx as u16, c_idx as u16);
      }

      let style = next.style_tab.get(cell.style_id);
      let next_sgr = (
        style.fg,
        style.bg,
        style.ul,
        cell.attr & !(attr::WIDE_CONT | attr::WIDE | attr::HAS_GRAPHEME),
      );
      push_sgr(out, cur_sgr, next_sgr);
      cur_sgr = next_sgr;
      let mut enc = [0u8; 4];
      out.extend_from_slice(cell.ch.encode_utf8(&mut enc).as_bytes());
      if let Some(gr) = next_rc.gr_at(c_idx as u16) {
        out.extend_from_slice(gr.as_bytes());
      }
      let step = if cell.width() == 2 { 2 } else { 1 };
      // Long runs of one glyph (progress bars, box rules, padding) collapse into `REP`.
      let mut repeat = 0usize;
      if step == 1 && cell.ch != ' ' {
        while c_idx + repeat + 1 < visible_end {
          let k = c_idx + repeat + 1;
          if next_rc.cell_li[k] == cell && next_rc.gr_at(k as u16).is_none() {
            repeat += 1;
          } else {
            break;
          }
        }
      }
      if repeat >= 5 {
        out.extend_from_slice(b"\x1b[");
        push_u16_dec(out, repeat as u16);
        out.push(b'b');
        c_idx += step * (repeat + 1);
      } else {
        c_idx += step;
      }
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
      forget_wrap(&mut cur_x, &mut cur_y, &mut wrap_ready_row);
      push_move_cursor(
        out,
        &mut cur_x,
        &mut cur_y,
        r_idx as u16,
        visible_end as u16,
      );
      push_sgr(out, cur_sgr, (0, 0, 0, 0));
      cur_sgr = (0, 0, 0, 0);
      out.extend_from_slice(b"\x1b[K");
    }
  }

  // A frame may not end in a pending wrap: the real cursor would stay one cell short of where we
  // believe it is, and the next frame would inherit that lie. Also force a move whenever the
  // position is unknown, so every frame ends with an exact cursor.
  forget_wrap(&mut cur_x, &mut cur_y, &mut wrap_ready_row);
  let cursor_moved = cur_x < 0
    || cur_y < 0
    || cur_x != i32::from(next.cursor.col)
    || cur_y != i32::from(next.cursor.row);

  // Sync modes (app_cursor, app_keypad, bracketed paste, focus, mouse, kbd, cursor style).
  let prev_mode = prev.map_or(0, |p| p.mode);
  let prev_mouse = prev.map_or(0, |p| p.mouse_mode);
  const MODE_SYNC_LI: &[(u16, &[u8], &[u8])] = &[
    (term_mode::APP_CURSOR, b"\x1b[?1h", b"\x1b[?1l"),
    (term_mode::APP_KEYPAD, b"\x1b=", b"\x1b>"),
    (term_mode::BRACKETED_PASTE, b"\x1b[?2004h", b"\x1b[?2004l"),
    (term_mode::FOCUS_EVENT, b"\x1b[?1004h", b"\x1b[?1004l"),
    // `DECSCNM` inverts every cell, so the outer terminal must flip the whole screen itself.
    (term_mode::REVERSE_VIDEO, b"\x1b[?5h", b"\x1b[?5l"),
    // `?1007` lets the outer terminal turn wheel events into cursor keys for the remote app.
    (term_mode::ALT_SCROLL, b"\x1b[?1007h", b"\x1b[?1007l"),
  ];
  for &(flag, on_seq, off_seq) in MODE_SYNC_LI {
    if full_redraw || (prev_mode & flag) != (next.mode & flag) {
      out.extend_from_slice(if next.has_mode(flag) { on_seq } else { off_seq });
    }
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
        push_u16_dec(out, prev_mouse);
        out.push(b'l');
      }
      out.extend_from_slice(b"\x1b[?");
      push_u16_dec(out, next.mouse_mode);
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
    push_u16_dec(out, next_kbd);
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
  push_sgr(out, cur_sgr, (0, 0, 0, 0));

  if out.len() == body_start {
    out.truncate(sync_start);
  } else {
    out.extend_from_slice(b"\x1b[?2026l");
  }
}
