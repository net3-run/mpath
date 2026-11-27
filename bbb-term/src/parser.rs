use fearless_simd::{Level, Simd, SimdBase, dispatch, u8x16, u8x32};
use memchr::memchr2;

use crate::{
  cell::{Color, attr},
  grid::{Screen, term_mode},
};

const MAX_PARAM_CNT: usize = 32;
const MAX_OSC_LEN: usize = 128 * 1024;
const OSC_RETAIN_CAP: usize = 4096;

#[inline]
fn find_non_printable_ascii_simd<S: Simd>(simd: S, data: &[u8]) -> usize {
  let lo = u8x32::splat(simd, 0x20);
  let hi = u8x32::splat(simd, 0x5F);
  let mut i = 0usize;
  while i + 32 <= data.len() {
    let v = u8x32::from_slice(simd, &data[i..i + 32]);
    let diff = simd.sub_u8x32(v, lo);
    let mask = simd.simd_ge_u8x32(diff, hi);
    let bits = simd.to_bitmask_mask8x32(mask) as u32;
    if bits != 0 {
      return i + bits.trailing_zeros() as usize;
    }
    i += 32;
  }
  while i < data.len() && data[i] >= 0x20 && data[i] < 0x7F {
    i += 1;
  }
  i
}

#[inline]
fn find_non_printable_ascii_simd16<S: Simd>(simd: S, data: &[u8]) -> usize {
  let lo = u8x16::splat(simd, 0x20);
  let hi = u8x16::splat(simd, 0x5F);
  let mut i = 0usize;
  while i + 16 <= data.len() {
    let v = u8x16::from_slice(simd, &data[i..i + 16]);
    let diff = simd.sub_u8x16(v, lo);
    let mask = simd.simd_ge_u8x16(diff, hi);
    let bits = simd.to_bitmask_mask8x16(mask) as u32;
    if bits != 0 {
      return i + bits.trailing_zeros() as usize;
    }
    i += 16;
  }
  while i < data.len() && data[i] >= 0x20 && data[i] < 0x7F {
    i += 1;
  }
  i
}

#[inline]
fn find_non_printable_ascii(level: Level, data: &[u8]) -> usize {
  if data.len() < 16 {
    let mut i = 0usize;
    while i < data.len() && data[i] >= 0x20 && data[i] < 0x7F {
      i += 1;
    }
    return i;
  }
  if data.len() < 32 {
    return dispatch!(level, simd => find_non_printable_ascii_simd16(simd, data));
  }
  dispatch!(level, simd => find_non_printable_ascii_simd(simd, data))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct CsiParam {
  val: u16,
  is_sub: bool,
}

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

/// Paul Williams VT500 single-pass DFA parser with SIMD printable/UTF-8/OSC scanning
/// and incremental UTF-8 accumulator.
#[derive(Clone, Debug)]
pub struct VtParser {
  simd_level: Level,
  state: VtState,
  utf8_buf: [u8; 4],
  utf8_len: u8,
  utf8_need: u8,
  param_li: [CsiParam; MAX_PARAM_CNT],
  param_cnt: usize,
  cur_param: u16,
  has_cur_param: bool,
  cur_is_sub: bool,
  trailing_sep: bool,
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
      simd_level: Level::new(),
      state: VtState::Ground,
      utf8_buf: [0; 4],
      utf8_len: 0,
      utf8_need: 0,
      param_li: [CsiParam::default(); MAX_PARAM_CNT],
      param_cnt: 0,
      cur_param: 0,
      has_cur_param: false,
      cur_is_sub: false,
      trailing_sep: false,
      private_prefix: 0,
      interm: 0,
      osc_buf: Vec::new(),
      osc_esc: false,
    }
  }

  /// Feeds raw PTY bytes into `screen`, appending any terminal DSR responses to `reply`.
  pub fn feed(&mut self, data: &[u8], screen: &mut Screen, reply: &mut Vec<u8>) {
    let mut i = 0usize;
    while i < data.len() {
      // Fast SIMD batch paths while cleanly in Ground state without pending UTF-8 bytes.
      if self.state == VtState::Ground && self.utf8_need == 0 {
        let ascii_len = find_non_printable_ascii(self.simd_level, &data[i..]);
        if ascii_len > 0 {
          screen.put_ascii_run(&data[i..i + ascii_len]);
          i += ascii_len;
        }
        while i < data.len() && (data[i] == b'\r' || data[i] == b'\n') {
          if data[i] == b'\r' {
            screen.cursor.col = 0;
            screen.cursor.wrap_pending = false;
          } else {
            screen.linefeed();
          }
          i += 1;
        }
        if i < data.len() && data[i] >= 0x80 {
          let u_start = i;
          i += 1;
          while i < data.len() && data[i] >= 0x80 {
            i += 1;
          }
          match str::from_utf8(&data[u_start..i]) {
            Ok(s) => {
              screen.put_utf8_run(s);
              continue;
            }
            Err(err) if err.valid_up_to() > 0 => {
              let valid = err.valid_up_to();
              // SAFETY: `Utf8Error::valid_up_to()` guarantees prefix UTF-8 validity.
              let s = unsafe { str::from_utf8_unchecked(&data[u_start..u_start + valid]) };
              screen.put_utf8_run(s);
              i = u_start + valid;
            }
            Err(_) => i = u_start,
          }
        }
        if i >= data.len() {
          break;
        }
        if data[i] == 0x1B
          && i + 1 < data.len()
          && data[i + 1] == b'['
          && let Some(next_i) = self.try_fast_csi(data, i, screen, reply)
        {
          i = next_i;
          continue;
        }
      }
      let b = data[i];
      i += 1;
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
            let ch = screen.map_gl(b);
            screen.put_char(ch);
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
                self.osc_esc = false;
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
          } else if !(0x20..=0x2F).contains(&b) {
            // `ESC ( 0` / `ESC ( B` / `ESC ) ...` designate the G0/G1 charsets.
            match self.interm {
              b'(' => screen.set_charset(0, b),
              b')' => screen.set_charset(1, b),
              _ => {}
            }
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
            self.trailing_sep = false;
            self.state = VtState::CsiParam;
          } else if b == b';' {
            self.push_param(0, false);
            self.trailing_sep = true;
            self.state = VtState::CsiParam;
          } else if b == b':' {
            self.push_param(0, false);
            self.cur_is_sub = true;
            self.trailing_sep = true;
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
            self.trailing_sep = false;
          } else if b == b';' {
            let val = if self.has_cur_param {
              self.cur_param
            } else {
              0
            };
            self.push_param(val, self.cur_is_sub);
            self.cur_param = 0;
            self.has_cur_param = false;
            self.cur_is_sub = false;
            self.trailing_sep = true;
          } else if b == b':' {
            let val = if self.has_cur_param {
              self.cur_param
            } else {
              0
            };
            self.push_param(val, self.cur_is_sub);
            self.cur_param = 0;
            self.has_cur_param = false;
            self.cur_is_sub = true;
            self.trailing_sep = true;
          } else if (0x20..=0x2F).contains(&b) {
            self.flush_cur_param();
            self.interm = b;
            self.state = VtState::CsiIntermediate;
          } else if (0x40..=0x7E).contains(&b) {
            self.flush_cur_param();
            self.exec_csi(b, screen, reply);
            self.state = VtState::Ground;
          } else if (0x3C..=0x3F).contains(&b) {
            self.state = VtState::CsiIgnore;
          }
        }
        VtState::CsiIntermediate => {
          if b == 0x1B {
            self.clear_seq();
            self.state = VtState::Escape;
          } else if b < 0x20 {
            Self::exec_c0(b, screen);
          } else if (0x20..=0x2F).contains(&b) {
            self.state = VtState::CsiIgnore;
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
              self.exec_osc(screen, reply);
              self.state = VtState::Ground;
              continue;
            }
            self.clear_seq();
            self.state = VtState::Escape;
            // Re-process `b` in `Escape` state so `\x1b]...\x1b[0m` is not truncated.
            i -= 1;
            continue;
          }
          if b == 0x07 {
            self.exec_osc(screen, reply);
            self.state = VtState::Ground;
          } else if b == 0x1B {
            self.osc_esc = true;
          } else {
            if b >= 0x20 && b != 0x7F && self.osc_buf.len() < MAX_OSC_LEN {
              self.osc_buf.push(b);
            }
            if i < data.len() {
              let rest = &data[i..];
              let span = memchr2(0x07, 0x1B, rest).unwrap_or(rest.len());
              if span > 0 {
                let take = span.min(MAX_OSC_LEN.saturating_sub(self.osc_buf.len()));
                let chunk = &rest[..take];
                if chunk.iter().all(|&c| c >= 0x20 && c != 0x7F) {
                  self.osc_buf.extend_from_slice(chunk);
                } else {
                  for &c in chunk {
                    if c >= 0x20 && c != 0x7F {
                      self.osc_buf.push(c);
                    }
                  }
                }
                i += span;
              }
            }
          }
        }
        VtState::DcsIgnore => {
          if self.osc_esc {
            self.osc_esc = false;
            if b == b'\\' || b == 0x07 {
              self.state = VtState::Ground;
            } else if b == 0x1B {
              self.osc_esc = true;
            }
          } else if b == 0x1B {
            self.osc_esc = true;
          } else if b == 0x07 {
            self.osc_esc = false;
            self.state = VtState::Ground;
          } else if i < data.len() {
            let rest = &data[i..];
            if let Some(off) = memchr2(0x07, 0x1B, rest) {
              i += off + 1;
              if rest[off] == 0x1B {
                self.osc_esc = true;
              } else {
                self.osc_esc = false;
                self.state = VtState::Ground;
              }
            } else {
              break;
            }
          }
        }
      }
    }
  }

  fn try_fast_csi(
    &mut self,
    data: &[u8],
    esc_idx: usize,
    screen: &mut Screen,
    reply: &mut Vec<u8>,
  ) -> Option<usize> {
    // Single-purpose sequences that dominate real traffic; skip the param machinery entirely.
    match &data[esc_idx..] {
      [0x1B, b'[', b'0', b'm', ..] | [0x1B, b'[', b'm', ..] => {
        let len = if data[esc_idx + 2] == b'0' { 4 } else { 3 };
        screen.cursor.fg = Color::DEFAULT.0;
        screen.cursor.bg = Color::DEFAULT.0;
        screen.cursor.ul = Color::DEFAULT.0;
        screen.cursor.attr = 0;
        return Some(esc_idx + len);
      }
      [0x1B, b'[', b'K', ..] => {
        screen.erase_line(0);
        return Some(esc_idx + 3);
      }
      [0x1B, b'[', b'2', b'J', ..] => {
        screen.erase_display(2);
        return Some(esc_idx + 4);
      }
      [0x1B, b'[', b'H', ..] => {
        screen.move_to(0, 0, false);
        return Some(esc_idx + 3);
      }
      _ => {}
    }
    let mut j = esc_idx + 2;
    let n = data.len();
    if j >= n {
      return None;
    }
    self.clear_seq();
    if (0x3C..=0x3F).contains(&data[j]) {
      self.private_prefix = data[j];
      j += 1;
    }
    while j < n {
      let b = data[j];
      if b.is_ascii_digit() {
        self.cur_param = self
          .cur_param
          .saturating_mul(10)
          .saturating_add(u16::from(b - b'0'));
        self.has_cur_param = true;
        self.trailing_sep = false;
        j += 1;
      } else if b == b';' {
        let val = if self.has_cur_param {
          self.cur_param
        } else {
          0
        };
        self.push_param(val, self.cur_is_sub);
        self.cur_param = 0;
        self.has_cur_param = false;
        self.cur_is_sub = false;
        self.trailing_sep = true;
        j += 1;
      } else if b == b':' {
        let val = if self.has_cur_param {
          self.cur_param
        } else {
          0
        };
        self.push_param(val, self.cur_is_sub);
        self.cur_param = 0;
        self.has_cur_param = false;
        self.cur_is_sub = true;
        self.trailing_sep = true;
        j += 1;
      } else {
        break;
      }
    }
    if j < n && (0x20..=0x2F).contains(&data[j]) {
      self.interm = data[j];
      j += 1;
    }
    if j < n && (0x40..=0x7E).contains(&data[j]) {
      self.flush_cur_param();
      self.exec_csi(data[j], screen, reply);
      return Some(j + 1);
    }
    self.clear_seq();
    None
  }

  #[inline]
  fn clear_seq(&mut self) {
    self.param_cnt = 0;
    self.cur_param = 0;
    self.has_cur_param = false;
    self.cur_is_sub = false;
    self.trailing_sep = false;
    self.private_prefix = 0;
    self.interm = 0;
  }

  #[inline]
  fn push_param(&mut self, val: u16, is_sub: bool) {
    if self.param_cnt < MAX_PARAM_CNT {
      self.param_li[self.param_cnt] = CsiParam { val, is_sub };
      self.param_cnt += 1;
    }
  }

  #[inline]
  fn flush_cur_param(&mut self) {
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
  fn param_or(&self, idx: usize, default: u16) -> u16 {
    if idx < self.param_cnt && self.param_li[idx].val != 0 {
      self.param_li[idx].val
    } else {
      default
    }
  }

  #[inline]
  fn param_raw(&self, idx: usize) -> u16 {
    if idx < self.param_cnt {
      self.param_li[idx].val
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
        screen.cursor.col = screen.next_tab(screen.cursor.col);
      }
      0x0A..=0x0C => screen.linefeed(),
      0x0D => {
        screen.cursor.wrap_pending = false;
        screen.cursor.col = 0;
      }
      // SO / SI invoke G1 / G0 as GL.
      0x0E => screen.select_gl(true),
      0x0F => screen.select_gl(false),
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
      b'H' => screen.set_tab_stop(screen.cursor.col),
      b'M' => screen.reverse_index(),
      b'c' => screen.reset(),
      b'=' => screen.set_mode(term_mode::APP_KEYPAD, true),
      b'>' => screen.set_mode(term_mode::APP_KEYPAD, false),
      _ => {}
    }
  }

  fn exec_osc(&mut self, screen: &mut Screen, reply: &mut Vec<u8>) {
    {
      let raw = self.osc_buf.as_slice();
      let (kind, body_opt) = match raw.iter().position(|&b| b == b';') {
        Some(sep) => (&raw[..sep], Some(&raw[sep + 1..])),
        None => (raw, None),
      };
      match kind {
        b"0" | b"2" => {
          if let Some(body) = body_opt
            && let Ok(title) = str::from_utf8(body)
          {
            screen.title.clear();
            screen.title.push_str(title);
            screen.title_rev = screen.title_rev.wrapping_add(1);
          }
        }
        b"112" if body_opt.is_none() => screen.push_osc(raw.to_vec()),
        b"10" if body_opt == Some(&b"?"[..]) => {
          reply.extend_from_slice(b"\x1b]10;rgb:ffff/ffff/ffff\x1b\\");
        }
        b"11" if body_opt == Some(&b"?"[..]) => {
          reply.extend_from_slice(b"\x1b]11;rgb:0000/0000/0000\x1b\\");
        }
        b"7" | b"8" | b"9" | b"133" if body_opt.is_some() => screen.push_osc(raw.to_vec()),
        b"12" if body_opt.is_some_and(|b| b != b"?") => screen.push_osc(raw.to_vec()),
        b"52" if body_opt.is_some_and(|b| b != b"?" && !b.ends_with(b";?")) => {
          screen.push_osc(raw.to_vec());
        }
        _ => {}
      }
    }
    self.osc_buf.clear();
    if self.osc_buf.capacity() > OSC_RETAIN_CAP {
      self.osc_buf.shrink_to(OSC_RETAIN_CAP);
    }
  }

  fn exec_csi(&self, final_byte: u8, screen: &mut Screen, reply: &mut Vec<u8>) {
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
          4 => u8::from(!screen.has_mode(term_mode::INSERT)) + 1,
          5 => u8::from(!screen.has_mode(term_mode::REVERSE_VIDEO)) + 1,
          1007 => u8::from(!screen.has_mode(term_mode::ALT_SCROLL)) + 1,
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
            let r = screen.cursor.row + 1;
            let c = screen.cursor.col + 1;
            push_dec_pair(reply, b"\x1b[?", r, c, b"R");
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
          let r = screen.cursor.row + 1;
          let c = screen.cursor.col + 1;
          push_dec_pair(reply, b"\x1b[", r, c, b"R");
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
      screen.cursor.ul = Color::DEFAULT.0;
      screen.cursor.attr = 0;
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
        0 => {
          screen.cursor.fg = Color::DEFAULT.0;
          screen.cursor.bg = Color::DEFAULT.0;
          screen.cursor.ul = Color::DEFAULT.0;
          screen.cursor.attr = 0;
        }
        1 => screen.cursor.attr |= attr::BOLD,
        2 => screen.cursor.attr |= attr::DIM,
        3 => screen.cursor.attr |= attr::ITALIC,
        4 => {
          let style = if let Some(first) = sub_li.first() {
            (first.val as u8).min(attr::UL_DASHED)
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

fn push_u16_dec(out: &mut Vec<u8>, mut val: u16) {
  let mut buf = [0u8; 5];
  let mut idx = buf.len();
  loop {
    idx -= 1;
    buf[idx] = b'0' + (val % 10) as u8;
    val /= 10;
    if val == 0 {
      break;
    }
  }
  out.extend_from_slice(&buf[idx..]);
}

fn push_dec_pair(out: &mut Vec<u8>, prefix: &[u8], first: u16, second: u16, suffix: &[u8]) {
  out.extend_from_slice(prefix);
  push_u16_dec(out, first);
  out.push(b';');
  push_u16_dec(out, second);
  out.extend_from_slice(suffix);
}
