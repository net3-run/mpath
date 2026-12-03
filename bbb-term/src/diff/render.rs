use super::{
  ScrollHint,
  ansi::{forget_wrap, push_cup, push_dec_u8, push_move_cursor, push_sgr},
  cell_equal_with, detect_scroll, row_equal_rc, row_equal_with, scrolled_prev_row,
};
use crate::{
  bufencode::push_u16_dec,
  cell::attr,
  grid::{Screen, term_mode},
};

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
      // `scroll_hint` is only produced together with a `prev` frame.
      prev.map_or((None, true), |p| {
        scrolled_prev_row(p.active_buf(), r_idx, hint)
      })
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
      if step == 1 && cell.ch != ' ' && !cell.has_grapheme() {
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
  /// One `(mode flag, enable sequence, disable sequence)` sync triple.
  type ModeSync = (u16, &'static [u8], &'static [u8]);
  const MODE_SYNC_LI: &[ModeSync] = &[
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
