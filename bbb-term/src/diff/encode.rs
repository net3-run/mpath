use mpath_codec::{Encode, Error as CodecError, Result as CodecResult, Writer};

use super::{
  HDR_BELL, HDR_CURSOR_POS, HDR_CURSOR_STYLE, HDR_FULL, HDR_MODES, HDR_OSC, HDR_ROWS, HDR_SCROLL,
  HDR_TITLE, HDR_WRAP_PENDING, MAX_OSC_BATCH, ROW_BLANK, ROW_CLEAR_TAIL, ROW_SPARSE, ROW_WRAPPED,
  RUN_ATTR, RUN_BG, RUN_FG, RUN_TEXT, RUN_UL, detect_scroll, row_equal_with, scrolled_prev_row,
};
use crate::{
  bufencode::{ENCODE_BUF_MIN, encode_buf_with},
  cell::{Cell, Color, Row, attr},
  grapheme::RowExtra,
  grid::{Screen, term_mode},
  style::StyleTable,
};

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
  if next_row.is_blank_row() {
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
      if !row_rc.is_blank_row() {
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
          None => is_fresh_blank && next_rc.is_blank_row(),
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
