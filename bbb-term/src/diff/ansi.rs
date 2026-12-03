use std::cmp::Ordering;

use crate::{
  bufencode::push_u16_dec,
  cell::{Color, attr},
};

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
pub(super) fn push_dec_u8(out: &mut Vec<u8>, v: u8) {
  push_u16_dec(out, u16::from(v));
}

#[inline]
pub(super) fn forget_wrap(cur_x: &mut i32, cur_y: &mut i32, wrap_ready_row: &mut Option<usize>) {
  if wrap_ready_row.take().is_some() {
    *cur_x = -1;
    *cur_y = -1;
  }
}

#[inline]
pub(super) fn push_cup(out: &mut Vec<u8>, row_1based: u16, col_1based: u16) {
  out.extend_from_slice(b"\x1b[");
  push_u16_dec(out, row_1based);
  if col_1based > 1 {
    out.push(b';');
    push_u16_dec(out, col_1based);
  }
  out.push(b'H');
}

pub(super) fn push_move_cursor(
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

pub(super) fn push_sgr(out: &mut Vec<u8>, cur: (u32, u32, u32, u16), next: (u32, u32, u32, u16)) {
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
