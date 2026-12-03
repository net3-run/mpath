use super::{CsiParam, MAX_PARAM_CNT, VtParser};
use crate::{
  bufencode::push_u16_dec,
  cell::{Color, attr},
  grid::{Screen, term_mode},
};

impl VtParser {
  #[inline]
  pub(super) fn clear_seq(&mut self) {
    self.param_cnt = 0;
    self.cur_param = 0;
    self.has_cur_param = false;
    self.cur_is_sub = false;
    self.trailing_sep = false;
    self.private_prefix = 0;
    self.interm = 0;
  }

  #[inline]
  pub(super) fn push_param(&mut self, val: u16, is_sub: bool) {
    if self.param_cnt < MAX_PARAM_CNT {
      self.param_li[self.param_cnt] = CsiParam { val, is_sub };
      self.param_cnt += 1;
    }
  }

  #[inline]
  pub(super) fn push_sep_param(&mut self, next_is_sub: bool) {
    let val = if self.has_cur_param {
      self.cur_param
    } else {
      0
    };
    self.push_param(val, self.cur_is_sub);
    self.cur_param = 0;
    self.has_cur_param = false;
    self.cur_is_sub = next_is_sub;
    self.trailing_sep = true;
  }

  #[inline]
  pub(super) fn flush_cur_param(&mut self) {
    if self.has_cur_param || self.cur_is_sub || self.trailing_sep {
      let val = if self.has_cur_param {
        self.cur_param
      } else {
        0
      };
      self.push_param(val, self.cur_is_sub);
      self.cur_param = 0;
      self.has_cur_param = false;
      self.cur_is_sub = false;
      self.trailing_sep = false;
    }
  }

  #[inline]
  pub(super) fn param_or(&self, idx: usize, default: u16) -> u16 {
    if idx < self.param_cnt && self.param_li[idx].val != 0 {
      self.param_li[idx].val
    } else {
      default
    }
  }

  #[inline]
  pub(super) fn param_raw(&self, idx: usize) -> u16 {
    if idx < self.param_cnt {
      self.param_li[idx].val
    } else {
      0
    }
  }
  pub(super) fn exec_csi(&self, final_byte: u8, screen: &mut Screen, reply: &mut Vec<u8>) {
    if self.private_prefix == b'?' {
      if self.interm == b'$' && final_byte == b'p' {
        let ps = self.param_raw(0);
        let pm = match ps {
          1 => u8::from(!screen.has_mode(term_mode::APP_CURSOR)) + 1,
          6 => u8::from(!screen.has_mode(term_mode::ORIGIN)) + 1,
          7 => u8::from(!screen.has_mode(term_mode::AUTOWRAP)) + 1,
          25 => u8::from(!screen.has_mode(term_mode::CURSOR_VISIBLE)) + 1,
          1000 | 1002 | 1003 => {
            if screen.mouse_mode == ps {
              1
            } else {
              2
            }
          }
          1004 => u8::from(!screen.has_mode(term_mode::FOCUS_EVENT)) + 1,
          1006 => u8::from(!screen.has_mode(term_mode::SGR_MOUSE)) + 1,
          5 => u8::from(!screen.has_mode(term_mode::REVERSE_VIDEO)) + 1,
          1007 => u8::from(!screen.has_mode(term_mode::ALT_SCROLL)) + 1,
          // Not a persistent mode: xterm reports it as recognised/set whenever queried.
          1048 => 1,
          1049 => u8::from(!screen.is_alt_screen()) + 1,
          2004 => u8::from(!screen.has_mode(term_mode::BRACKETED_PASTE)) + 1,
          2026 => u8::from(!screen.has_mode(term_mode::SYNC_OUTPUT)) + 1,
          _ => 0,
        };
        push_dec_pair(reply, b"\x1b[?", ps, u16::from(pm), b"$y");
        return;
      }
      if self.interm != 0 {
        return;
      }
      match final_byte {
        b'u' => {
          reply.extend_from_slice(b"\x1b[?");
          push_u16_dec(reply, screen.kbd_flags());
          reply.push(b'u');
        }
        b'm' if self.param_raw(0) == 4 => {
          reply.extend_from_slice(b"\x1b[>4;");
          push_u16_dec(reply, u16::from(screen.modify_other_keys));
          reply.push(b'm');
        }
        b'n' => match self.param_raw(0) {
          5 => reply.extend_from_slice(b"\x1b[?0n"),
          6 => {
            let base_row = if screen.has_mode(term_mode::ORIGIN) {
              screen.cursor.row.saturating_sub(screen.scroll_top)
            } else {
              screen.cursor.row
            };
            push_dec_pair(
              reply,
              b"\x1b[?",
              base_row.saturating_add(1),
              screen.cursor.col.saturating_add(1),
              b"R",
            );
          }
          _ => {}
        },
        b'h' | b'l' => {
          let enable = final_byte == b'h';
          for p in self.param_li.iter().take(self.param_cnt) {
            let param = p.val;
            match param {
              1 => screen.set_mode(term_mode::APP_CURSOR, enable),
              6 => {
                screen.set_mode(term_mode::ORIGIN, enable);
                screen.move_to(0, 0, true);
              }
              7 => screen.set_mode(term_mode::AUTOWRAP, enable),
              25 => screen.set_mode(term_mode::CURSOR_VISIBLE, enable),
              47 => screen.set_alt_screen(enable, false),
              1047 => screen.set_alt_screen(enable, true),
              1049 => {
                if enable {
                  screen.save_cursor();
                  screen.set_alt_screen(true, true);
                } else {
                  screen.set_alt_screen(false, false);
                  screen.restore_cursor();
                }
              }
              1000 | 1002 | 1003 => {
                if enable {
                  screen.mouse_mode = param;
                } else if screen.mouse_mode == param {
                  screen.mouse_mode = 0;
                }
              }
              1004 => screen.set_mode(term_mode::FOCUS_EVENT, enable),
              1006 => screen.set_mode(term_mode::SGR_MOUSE, enable),
              5 => screen.set_mode(term_mode::REVERSE_VIDEO, enable),
              1007 => screen.set_mode(term_mode::ALT_SCROLL, enable),
              1048 => {
                if enable {
                  screen.save_cursor();
                } else {
                  screen.restore_cursor();
                }
              }
              2004 => screen.set_mode(term_mode::BRACKETED_PASTE, enable),
              2026 => screen.set_mode(term_mode::SYNC_OUTPUT, enable),
              _ => {}
            }
          }
        }
        _ => {}
      }
      return;
    }

    if self.private_prefix == b'>' {
      if self.interm != 0 {
        return;
      }
      match final_byte {
        b'c' if self.param_raw(0) == 0 => reply.extend_from_slice(b"\x1b[>0;10;1c"),
        b'q' if self.param_raw(0) == 0 => reply.extend_from_slice(
          concat!("\x1bP>|bbb ", env!("CARGO_PKG_VERSION"), "\x1b\\").as_bytes(),
        ),
        b'u' => screen.push_kbd_flags(self.param_raw(0)),
        b'm' if self.param_raw(0) == 4 => {
          screen.modify_other_keys = self.param_raw(1).min(2) as u8;
        }
        _ => {}
      }
      return;
    }

    if self.private_prefix == b'<' {
      if self.interm == 0 && final_byte == b'u' {
        screen.pop_kbd_flags(self.param_or(0, 1));
      }
      return;
    }

    if self.private_prefix == b'=' {
      if self.interm == 0 && final_byte == b'u' {
        screen.update_kbd_flags(self.param_raw(0), self.param_or(1, 1));
      }
      return;
    }

    if self.private_prefix != 0 {
      return;
    }

    if self.interm == 0 && (final_byte == b'h' || final_byte == b'l') {
      let enable = final_byte == b'h';
      for p in self.param_li.iter().take(self.param_cnt) {
        if p.val == 4 {
          screen.set_mode(term_mode::INSERT, enable);
        }
      }
      return;
    }

    if self.interm != 0 {
      match (self.interm, final_byte) {
        (b' ', b'q') => {
          let style = self.param_raw(0);
          if style <= 6 {
            screen.cursor_style = style as u8;
          }
        }
        (b'!', b'p') => screen.soft_reset(),
        // ANSI mode query: only IRM is an ANSI (non-private) mode we track.
        (b'$', b'p') => {
          let ps = self.param_raw(0);
          let pm = match ps {
            4 => u8::from(!screen.has_mode(term_mode::INSERT)) + 1,
            _ => 0,
          };
          push_dec_pair(reply, b"\x1b[", ps, u16::from(pm), b"$y");
        }
        _ => {}
      }
      return;
    }

    match final_byte {
      b'A' => {
        screen.cursor.wrap_pending = false;
        let n = self.param_or(0, 1);
        let floor = screen.row_floor();
        screen.cursor.row = screen.cursor.row.saturating_sub(n).max(floor);
      }
      b'B' | b'e' => {
        screen.cursor.wrap_pending = false;
        let n = self.param_or(0, 1);
        let ceil = screen.row_ceil();
        screen.cursor.row = screen.cursor.row.saturating_add(n).min(ceil);
      }
      b'C' | b'a' => {
        screen.cursor.wrap_pending = false;
        let n = self.param_or(0, 1);
        screen.cursor.col = screen.cursor.col.saturating_add(n).min(screen.cols - 1);
      }
      b'D' => {
        screen.cursor.wrap_pending = false;
        let n = self.param_or(0, 1);
        screen.cursor.col = screen.cursor.col.saturating_sub(n);
      }
      b'E' => {
        screen.cursor.wrap_pending = false;
        let n = self.param_or(0, 1);
        let ceil = screen.row_ceil();
        screen.cursor.col = 0;
        screen.cursor.row = screen.cursor.row.saturating_add(n).min(ceil);
      }
      b'F' => {
        screen.cursor.wrap_pending = false;
        let n = self.param_or(0, 1);
        let floor = screen.row_floor();
        screen.cursor.col = 0;
        screen.cursor.row = screen.cursor.row.saturating_sub(n).max(floor);
      }
      b'G' | b'`' => {
        let col = self.param_or(0, 1).saturating_sub(1);
        screen.move_to(col, screen.cursor.row, false);
      }
      b'd' => {
        let row = self.param_or(0, 1).saturating_sub(1);
        screen.move_to(screen.cursor.col, row, true);
      }
      b'H' | b'f' => {
        let row = self.param_or(0, 1).saturating_sub(1);
        let col = self.param_or(1, 1).saturating_sub(1);
        screen.move_to(col, row, true);
      }
      b'J' => screen.erase_display(self.param_raw(0)),
      b'K' => screen.erase_line(self.param_raw(0)),
      b'L' => {
        screen.cursor.col = 0;
        screen.cursor.wrap_pending = false;
        let n = self.param_or(0, 1);
        if screen.cursor.row >= screen.scroll_top && screen.cursor.row <= screen.scroll_bottom {
          screen.scroll_down_range(screen.cursor.row, screen.scroll_bottom, n);
        }
      }
      b'M' => {
        screen.cursor.col = 0;
        screen.cursor.wrap_pending = false;
        let n = self.param_or(0, 1);
        if screen.cursor.row >= screen.scroll_top && screen.cursor.row <= screen.scroll_bottom {
          screen.scroll_up_range(screen.cursor.row, screen.scroll_bottom, n);
        }
      }
      b'P' => {
        screen.cursor.wrap_pending = false;
        screen.delete_char_run(self.param_or(0, 1));
      }
      b'@' => {
        screen.cursor.wrap_pending = false;
        screen.insert_char_run(self.param_or(0, 1));
      }
      b'X' => {
        screen.cursor.wrap_pending = false;
        screen.erase_char_run(self.param_or(0, 1));
      }
      b'b' => {
        let ch = screen.last_ch;
        let max_rep = screen.cols.saturating_mul(screen.rows);
        let n = self.param_or(0, 1).min(max_rep);
        for _ in 0..n {
          screen.put_char(ch);
        }
      }
      b'I' => {
        screen.cursor.wrap_pending = false;
        let n = self.param_or(0, 1);
        let mut col = screen.cursor.col;
        for _ in 0..n {
          col = screen.next_tab(col);
        }
        screen.cursor.col = col;
      }
      b'Z' => {
        screen.cursor.wrap_pending = false;
        let n = self.param_or(0, 1);
        let mut col = screen.cursor.col;
        for _ in 0..n {
          col = screen.prev_tab(col);
        }
        screen.cursor.col = col;
      }
      b'g' => match self.param_raw(0) {
        0 => screen.clear_tab_stop(screen.cursor.col),
        3 => screen.clear_all_tab_stop(),
        _ => {}
      },
      b't' => {
        if self.param_raw(0) == 18 {
          let r = screen.rows;
          let c = screen.cols;
          push_dec_pair(reply, b"\x1b[8;", r, c, b"t");
        }
      }
      b'S' => {
        let n = self.param_or(0, 1);
        screen.scroll_up_range(screen.scroll_top, screen.scroll_bottom, n);
      }
      b'T' => {
        let n = self.param_or(0, 1);
        screen.scroll_down_range(screen.scroll_top, screen.scroll_bottom, n);
      }
      b'r' => {
        let top = self.param_or(0, 1).saturating_sub(1);
        let bot = self
          .param_or(1, screen.rows)
          .saturating_sub(1)
          .min(screen.rows - 1);
        if top < bot {
          screen.scroll_top = top;
          screen.scroll_bottom = bot;
        } else {
          screen.scroll_top = 0;
          screen.scroll_bottom = screen.rows - 1;
        }
        screen.move_to(0, 0, true);
      }
      b's' => screen.save_cursor(),
      b'u' => screen.restore_cursor(),
      b'c' => {
        if self.param_raw(0) == 0 {
          reply.extend_from_slice(b"\x1b[?62;1;2;6;22c");
        }
      }
      b'm' => self.apply_sgr(screen),
      b'n' => match self.param_raw(0) {
        5 => reply.extend_from_slice(b"\x1b[0n"),
        6 => {
          let base_row = if screen.has_mode(term_mode::ORIGIN) {
            screen.cursor.row.saturating_sub(screen.scroll_top)
          } else {
            screen.cursor.row
          };
          push_dec_pair(
            reply,
            b"\x1b[",
            base_row.saturating_add(1),
            screen.cursor.col.saturating_add(1),
            b"R",
          );
        }
        _ => {}
      },
      _ => {}
    }
  }

  pub(super) fn apply_sgr(&self, screen: &mut Screen) {
    if self.param_cnt == 0 {
      screen.cursor.reset_sgr();
      return;
    }
    let mut i = 0usize;
    while i < self.param_cnt {
      let p = self.param_li[i].val;
      let mut sub_end = i + 1;
      while sub_end < self.param_cnt && self.param_li[sub_end].is_sub {
        sub_end += 1;
      }
      let sub_li = &self.param_li[i + 1..sub_end];
      let mut next_i = sub_end;

      match p {
        0 => screen.cursor.reset_sgr(),
        1 => screen.cursor.attr |= attr::BOLD,
        2 => screen.cursor.attr |= attr::DIM,
        3 => screen.cursor.attr |= attr::ITALIC,
        4 => {
          let style = if let Some(first) = sub_li.first() {
            first.val.min(u16::from(attr::UL_DASHED)) as u8
          } else {
            attr::UL_SINGLE
          };
          screen.cursor.attr = attr::set_underline_style(screen.cursor.attr, style);
        }
        5 | 6 => screen.cursor.attr |= attr::BLINK,
        7 => screen.cursor.attr |= attr::REVERSE,
        8 => screen.cursor.attr |= attr::HIDDEN,
        9 => screen.cursor.attr |= attr::STRIKE,
        21 => {
          screen.cursor.attr = attr::set_underline_style(screen.cursor.attr, attr::UL_DOUBLE);
        }
        22 => screen.cursor.attr &= !(attr::BOLD | attr::DIM),
        23 => screen.cursor.attr &= !attr::ITALIC,
        24 => {
          screen.cursor.attr = attr::set_underline_style(screen.cursor.attr, attr::UL_NONE);
        }
        25 => screen.cursor.attr &= !attr::BLINK,
        27 => screen.cursor.attr &= !attr::REVERSE,
        28 => screen.cursor.attr &= !attr::HIDDEN,
        29 => screen.cursor.attr &= !attr::STRIKE,
        30..=37 => screen.cursor.fg = Color::indexed((p - 30) as u8).0,
        39 => screen.cursor.fg = Color::DEFAULT.0,
        40..=47 => screen.cursor.bg = Color::indexed((p - 40) as u8).0,
        49 => screen.cursor.bg = Color::DEFAULT.0,
        59 => screen.cursor.ul = Color::DEFAULT.0,
        90..=97 => screen.cursor.fg = Color::indexed((p - 90 + 8) as u8).0,
        100..=107 => screen.cursor.bg = Color::indexed((p - 100 + 8) as u8).0,
        38 | 48 | 58 => {
          let slot = match p {
            38 => 0,
            48 => 1,
            _ => 2,
          };
          let color_opt = if !sub_li.is_empty() {
            if sub_li[0].val == 5 && sub_li.len() >= 2 {
              Some(Color::indexed((sub_li[1].val & 0xFF) as u8).0)
            } else if sub_li[0].val == 2 && sub_li.len() >= 5 {
              Some(
                Color::rgb(
                  (sub_li[2].val & 0xFF) as u8,
                  (sub_li[3].val & 0xFF) as u8,
                  (sub_li[4].val & 0xFF) as u8,
                )
                .0,
              )
            } else if sub_li[0].val == 2 && sub_li.len() == 4 {
              Some(
                Color::rgb(
                  (sub_li[1].val & 0xFF) as u8,
                  (sub_li[2].val & 0xFF) as u8,
                  (sub_li[3].val & 0xFF) as u8,
                )
                .0,
              )
            } else {
              None
            }
          } else if i + 2 < self.param_cnt
            && !self.param_li[i + 1].is_sub
            && self.param_li[i + 1].val == 5
          {
            let idx = (self.param_li[i + 2].val & 0xFF) as u8;
            next_i = i + 3;
            Some(Color::indexed(idx).0)
          } else if i + 4 < self.param_cnt
            && !self.param_li[i + 1].is_sub
            && self.param_li[i + 1].val == 2
          {
            let r = (self.param_li[i + 2].val & 0xFF) as u8;
            let g = (self.param_li[i + 3].val & 0xFF) as u8;
            let b = (self.param_li[i + 4].val & 0xFF) as u8;
            next_i = i + 5;
            Some(Color::rgb(r, g, b).0)
          } else {
            None
          };
          if let Some(color) = color_opt {
            match slot {
              0 => screen.cursor.fg = color,
              1 => screen.cursor.bg = color,
              _ => screen.cursor.ul = color,
            }
          }
        }
        _ => {}
      }
      i = next_i;
    }
  }
}

fn push_dec_pair(out: &mut Vec<u8>, prefix: &[u8], first: u16, second: u16, suffix: &[u8]) {
  out.extend_from_slice(prefix);
  push_u16_dec(out, first);
  out.push(b';');
  push_u16_dec(out, second);
  out.extend_from_slice(suffix);
}
