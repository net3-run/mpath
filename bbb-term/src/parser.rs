use std::mem;

use crate::{
  cell::{Color, attr},
  grid::{Screen, term_mode},
};

const MAX_PARAM_CNT: usize = 16;
const MAX_OSC_LEN: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VtState {
  Ground,
  Escape,
  EscapeIntermediate,
  CsiEntry,
  CsiParam,
  CsiIntermediate,
  CsiIgnore,
  OscString,
  DcsIgnore,
}

/// Paul Williams VT500 single-pass DFA parser with incremental UTF-8 accumulator.
#[derive(Clone, Debug)]
pub struct VtParser {
  state: VtState,
  utf8_buf: [u8; 4],
  utf8_len: u8,
  utf8_need: u8,
  param_li: [u16; MAX_PARAM_CNT],
  param_cnt: usize,
  cur_param: u16,
  has_cur_param: bool,
  private_prefix: u8,
  interm: u8,
  osc_buf: Vec<u8>,
  osc_esc: bool,
}

impl Default for VtParser {
  fn default() -> Self {
    Self::new()
  }
}

impl VtParser {
  #[must_use]
  pub fn new() -> Self {
    Self {
      state: VtState::Ground,
      utf8_buf: [0; 4],
      utf8_len: 0,
      utf8_need: 0,
      param_li: [0; MAX_PARAM_CNT],
      param_cnt: 0,
      cur_param: 0,
      has_cur_param: false,
      private_prefix: 0,
      interm: 0,
      osc_buf: Vec::new(),
      osc_esc: false,
    }
  }

  /// Feeds raw PTY bytes into `screen`, appending any terminal DSR responses to `reply`.
  pub fn feed(&mut self, data: &[u8], screen: &mut Screen, reply: &mut Vec<u8>) {
    for &b in data {
      // Incremental UTF-8 continuation bytes in Ground state.
      if self.state == VtState::Ground && self.utf8_need > 0 {
        if (b & 0xC0) == 0x80 {
          let idx = usize::from(self.utf8_len);
          self.utf8_buf[idx] = b;
          self.utf8_len += 1;
          if self.utf8_len == self.utf8_need {
            let len = usize::from(self.utf8_len);
            self.utf8_len = 0;
            self.utf8_need = 0;
            if let Ok(s) = str::from_utf8(&self.utf8_buf[..len])
              && let Some(ch) = s.chars().next()
            {
              screen.put_char(ch);
            }
          }
          continue;
        }
        self.utf8_len = 0;
        self.utf8_need = 0;
      }

      if self.state == VtState::Ground && b >= 0x80 {
        let need = if (b & 0xE0) == 0xC0 {
          2
        } else if (b & 0xF0) == 0xE0 {
          3
        } else if (b & 0xF8) == 0xF0 {
          4
        } else {
          0
        };
        if need > 0 {
          self.utf8_buf[0] = b;
          self.utf8_len = 1;
          self.utf8_need = need;
          continue;
        }
        // C1 8-bit controls or invalid bytes are ignored/resynced cleanly.
        continue;
      }

      match self.state {
        VtState::Ground => {
          if b == 0x1B {
            self.clear_seq();
            self.state = VtState::Escape;
          } else if b < 0x20 || b == 0x7F {
            Self::exec_c0(b, screen);
          } else {
            screen.put_char(char::from(b));
          }
        }
        VtState::Escape => {
          if b == 0x1B {
            self.clear_seq();
          } else if b < 0x20 {
            Self::exec_c0(b, screen);
          } else {
            match b {
              b'[' => {
                self.clear_seq();
                self.state = VtState::CsiEntry;
              }
              b']' => {
                self.osc_buf.clear();
                self.osc_esc = false;
                self.state = VtState::OscString;
              }
              b'P' | b'^' | b'_' | b'X' => {
                self.state = VtState::DcsIgnore;
              }
              0x20..=0x2F => {
                self.interm = b;
                self.state = VtState::EscapeIntermediate;
              }
              0x30..=0x7E => {
                Self::exec_esc(b, screen);
                self.state = VtState::Ground;
              }
              _ => self.state = VtState::Ground,
            }
          }
        }
        VtState::EscapeIntermediate => {
          if b == 0x1B {
            self.clear_seq();
            self.state = VtState::Escape;
          } else if b < 0x20 {
            Self::exec_c0(b, screen);
          } else if (0x30..=0x7E).contains(&b) {
            // Charset designators like `ESC ( B` or `ESC ) 0` are accepted silently.
            self.state = VtState::Ground;
          } else if !(0x20..=0x2F).contains(&b) {
            self.state = VtState::Ground;
          }
        }
        VtState::CsiEntry => {
          if b == 0x1B {
            self.clear_seq();
            self.state = VtState::Escape;
          } else if b < 0x20 {
            Self::exec_c0(b, screen);
          } else if b.is_ascii_digit() {
            self.cur_param = u16::from(b - b'0');
            self.has_cur_param = true;
            self.state = VtState::CsiParam;
          } else if b == b';' {
            self.push_param(0);
            self.state = VtState::CsiParam;
          } else if (0x3C..=0x3F).contains(&b) {
            self.private_prefix = b;
            self.state = VtState::CsiParam;
          } else if (0x20..=0x2F).contains(&b) {
            self.interm = b;
            self.state = VtState::CsiIntermediate;
          } else if (0x40..=0x7E).contains(&b) {
            self.exec_csi(b, screen, reply);
            self.state = VtState::Ground;
          } else if b == b':' {
            self.state = VtState::CsiIgnore;
          }
        }
        VtState::CsiParam => {
          if b == 0x1B {
            self.clear_seq();
            self.state = VtState::Escape;
          } else if b < 0x20 {
            Self::exec_c0(b, screen);
          } else if b.is_ascii_digit() {
            self.cur_param = self
              .cur_param
              .saturating_mul(10)
              .saturating_add(u16::from(b - b'0'));
            self.has_cur_param = true;
          } else if b == b';' {
            let val = if self.has_cur_param {
              self.cur_param
            } else {
              0
            };
            self.push_param(val);
            self.cur_param = 0;
            self.has_cur_param = false;
          } else if (0x20..=0x2F).contains(&b) {
            self.interm = b;
            self.state = VtState::CsiIntermediate;
          } else if (0x40..=0x7E).contains(&b) {
            if self.has_cur_param {
              self.push_param(self.cur_param);
              self.cur_param = 0;
              self.has_cur_param = false;
            }
            self.exec_csi(b, screen, reply);
            self.state = VtState::Ground;
          } else if b == b':' || (0x3C..=0x3F).contains(&b) {
            self.state = VtState::CsiIgnore;
          }
        }
        VtState::CsiIntermediate => {
          if b == 0x1B {
            self.clear_seq();
            self.state = VtState::Escape;
          } else if b < 0x20 {
            Self::exec_c0(b, screen);
          } else if (0x40..=0x7E).contains(&b) {
            self.exec_csi(b, screen, reply);
            self.state = VtState::Ground;
          } else if (0x30..=0x3F).contains(&b) {
            self.state = VtState::CsiIgnore;
          }
        }
        VtState::CsiIgnore => {
          if b == 0x1B {
            self.clear_seq();
            self.state = VtState::Escape;
          } else if b < 0x20 {
            Self::exec_c0(b, screen);
          } else if (0x40..=0x7E).contains(&b) {
            self.state = VtState::Ground;
          }
        }
        VtState::OscString => {
          if self.osc_esc {
            self.osc_esc = false;
            if b == b'\\' {
              self.exec_osc(screen);
              self.state = VtState::Ground;
              continue;
            }
            self.clear_seq();
            self.state = VtState::Escape;
            continue;
          }
          if b == 0x07 {
            self.exec_osc(screen);
            self.state = VtState::Ground;
          } else if b == 0x1B {
            self.osc_esc = true;
          } else if self.osc_buf.len() < MAX_OSC_LEN {
            self.osc_buf.push(b);
          }
        }
        VtState::DcsIgnore => {
          if self.osc_esc {
            self.osc_esc = false;
            if b == b'\\' {
              self.state = VtState::Ground;
            }
          } else if b == 0x1B {
            self.osc_esc = true;
          } else if b == 0x07 {
            self.state = VtState::Ground;
          }
        }
      }
    }
  }

  #[inline]
  fn clear_seq(&mut self) {
    self.param_cnt = 0;
    self.cur_param = 0;
    self.has_cur_param = false;
    self.private_prefix = 0;
    self.interm = 0;
  }

  #[inline]
  fn push_param(&mut self, val: u16) {
    if self.param_cnt < MAX_PARAM_CNT {
      self.param_li[self.param_cnt] = val;
      self.param_cnt += 1;
    }
  }

  #[inline]
  fn param_or(&self, idx: usize, default: u16) -> u16 {
    if idx < self.param_cnt && self.param_li[idx] != 0 {
      self.param_li[idx]
    } else {
      default
    }
  }

  #[inline]
  fn param_raw(&self, idx: usize) -> u16 {
    if idx < self.param_cnt {
      self.param_li[idx]
    } else {
      0
    }
  }

  fn exec_c0(b: u8, screen: &mut Screen) {
    match b {
      0x07 => screen.bell_cnt = screen.bell_cnt.wrapping_add(1),
      0x08 => {
        screen.cursor.wrap_pending = false;
        screen.cursor.col = screen.cursor.col.saturating_sub(1);
      }
      0x09 => {
        screen.cursor.wrap_pending = false;
        let next = ((screen.cursor.col / 8) + 1) * 8;
        screen.cursor.col = next.min(screen.cols - 1);
      }
      0x0A..=0x0C => screen.linefeed(),
      0x0D => {
        screen.cursor.wrap_pending = false;
        screen.cursor.col = 0;
      }
      _ => {}
    }
  }

  fn exec_esc(b: u8, screen: &mut Screen) {
    match b {
      b'7' => screen.save_cursor(),
      b'8' => screen.restore_cursor(),
      b'D' => screen.linefeed(),
      b'E' => {
        screen.cursor.col = 0;
        screen.linefeed();
      }
      b'M' => screen.reverse_index(),
      b'c' => screen.reset(),
      b'=' => screen.set_mode(term_mode::APP_KEYPAD, true),
      b'>' => screen.set_mode(term_mode::APP_KEYPAD, false),
      _ => {}
    }
  }

  fn exec_osc(&mut self, screen: &mut Screen) {
    let raw = mem::take(&mut self.osc_buf);
    let Some(sep) = raw.iter().position(|&b| b == b';') else {
      return;
    };
    let kind = &raw[..sep];
    let body = &raw[sep + 1..];
    if (kind == b"0" || kind == b"2")
      && let Ok(title) = str::from_utf8(body)
    {
      screen.title.clear();
      screen.title.push_str(title);
      screen.title_rev = screen.title_rev.wrapping_add(1);
    }
  }

  fn exec_csi(&self, final_byte: u8, screen: &mut Screen, reply: &mut Vec<u8>) {
    if self.private_prefix == b'?' {
      let enable = match final_byte {
        b'h' => true,
        b'l' => false,
        _ => return,
      };
      for &param in self.param_li.iter().take(self.param_cnt) {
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
            screen.mouse_mode = if enable { param } else { 0 };
          }
          1004 => screen.set_mode(term_mode::FOCUS_EVENT, enable),
          1006 => screen.set_mode(term_mode::SGR_MOUSE, enable),
          2004 => screen.set_mode(term_mode::BRACKETED_PASTE, enable),
          _ => {}
        }
      }
      return;
    }

    if self.private_prefix == b'>' {
      if final_byte == b'c' && self.param_raw(0) == 0 {
        reply.extend_from_slice(b"\x1b[>0;10;1c");
      }
      return;
    }

    if self.private_prefix != 0 {
      return;
    }

    match final_byte {
      b'A' => {
        screen.cursor.wrap_pending = false;
        let n = self.param_or(0, 1);
        let floor = if screen.has_mode(term_mode::ORIGIN) {
          screen.scroll_top
        } else {
          0
        };
        screen.cursor.row = screen.cursor.row.saturating_sub(n).max(floor);
      }
      b'B' | b'e' => {
        screen.cursor.wrap_pending = false;
        let n = self.param_or(0, 1);
        let ceil = if screen.has_mode(term_mode::ORIGIN) {
          screen.scroll_bottom
        } else {
          screen.rows - 1
        };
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
        screen.cursor.col = 0;
        screen.cursor.row = screen.cursor.row.saturating_add(n).min(screen.rows - 1);
      }
      b'F' => {
        screen.cursor.wrap_pending = false;
        let n = self.param_or(0, 1);
        screen.cursor.col = 0;
        screen.cursor.row = screen.cursor.row.saturating_sub(n);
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
        let n = self.param_or(0, 1);
        if screen.cursor.row >= screen.scroll_top && screen.cursor.row <= screen.scroll_bottom {
          screen.scroll_down_range(screen.cursor.row, screen.scroll_bottom, n);
        }
      }
      b'M' => {
        let n = self.param_or(0, 1);
        if screen.cursor.row >= screen.scroll_top && screen.cursor.row <= screen.scroll_bottom {
          screen.scroll_up_range(screen.cursor.row, screen.scroll_bottom, n);
        }
      }
      b'P' => screen.delete_chars(self.param_or(0, 1)),
      b'@' => screen.insert_chars(self.param_or(0, 1)),
      b'X' => screen.erase_chars(self.param_or(0, 1)),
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
          let r = screen.cursor.row + 1;
          let c = screen.cursor.col + 1;
          let resp = format!("\x1b[{r};{c}R");
          reply.extend_from_slice(resp.as_bytes());
        }
        _ => {}
      },
      _ => {}
    }
  }

  fn apply_sgr(&self, screen: &mut Screen) {
    if self.param_cnt == 0 {
      screen.cursor.fg = Color::DEFAULT.0;
      screen.cursor.bg = Color::DEFAULT.0;
      screen.cursor.attr = 0;
      return;
    }
    let mut i = 0usize;
    while i < self.param_cnt {
      let p = self.param_li[i];
      match p {
        0 => {
          screen.cursor.fg = Color::DEFAULT.0;
          screen.cursor.bg = Color::DEFAULT.0;
          screen.cursor.attr = 0;
        }
        1 => screen.cursor.attr |= attr::BOLD,
        2 => screen.cursor.attr |= attr::DIM,
        3 => screen.cursor.attr |= attr::ITALIC,
        4 => screen.cursor.attr |= attr::UNDERLINE,
        5 | 6 => screen.cursor.attr |= attr::BLINK,
        7 => screen.cursor.attr |= attr::REVERSE,
        8 => screen.cursor.attr |= attr::HIDDEN,
        9 => screen.cursor.attr |= attr::STRIKE,
        21 | 22 => screen.cursor.attr &= !(attr::BOLD | attr::DIM),
        23 => screen.cursor.attr &= !attr::ITALIC,
        24 => screen.cursor.attr &= !attr::UNDERLINE,
        25 => screen.cursor.attr &= !attr::BLINK,
        27 => screen.cursor.attr &= !attr::REVERSE,
        28 => screen.cursor.attr &= !attr::HIDDEN,
        29 => screen.cursor.attr &= !attr::STRIKE,
        30..=37 => screen.cursor.fg = Color::indexed((p - 30) as u8).0,
        39 => screen.cursor.fg = Color::DEFAULT.0,
        40..=47 => screen.cursor.bg = Color::indexed((p - 40) as u8).0,
        49 => screen.cursor.bg = Color::DEFAULT.0,
        90..=97 => screen.cursor.fg = Color::indexed((p - 90 + 8) as u8).0,
        100..=107 => screen.cursor.bg = Color::indexed((p - 100 + 8) as u8).0,
        38 | 48 => {
          let is_fg = p == 38;
          if i + 2 < self.param_cnt && self.param_li[i + 1] == 5 {
            let idx = (self.param_li[i + 2] & 0xFF) as u8;
            let color = Color::indexed(idx).0;
            if is_fg {
              screen.cursor.fg = color;
            } else {
              screen.cursor.bg = color;
            }
            i += 2;
          } else if i + 4 < self.param_cnt && self.param_li[i + 1] == 2 {
            let r = (self.param_li[i + 2] & 0xFF) as u8;
            let g = (self.param_li[i + 3] & 0xFF) as u8;
            let b = (self.param_li[i + 4] & 0xFF) as u8;
            let color = Color::rgb(r, g, b).0;
            if is_fg {
              screen.cursor.fg = color;
            } else {
              screen.cursor.bg = color;
            }
            i += 4;
          }
        }
        _ => {}
      }
      i += 1;
    }
  }
}
