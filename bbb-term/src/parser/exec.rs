use memchr::memchr2;

use super::VtParser;
use crate::grid::{Screen, term_mode};

const MAX_OSC_LEN: usize = 128 * 1024;
const OSC_RETAIN_CAP: usize = 4096;

impl VtParser {
  /// Appends one OSC body byte and then consumes the rest of the body in one memory scan.
  pub(super) fn osc_bulk(&mut self, b: u8, data: &[u8], i: &mut usize) {
    if b >= 0x20 && b != 0x7F && self.osc_buf.len() < MAX_OSC_LEN {
      self.osc_buf.push(b);
    }
    if *i < data.len() {
      let rest = &data[*i..];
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
        *i += span;
      }
    }
  }
  pub(super) fn exec_c0(b: u8, screen: &mut Screen) {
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

  pub(super) fn exec_esc(b: u8, screen: &mut Screen) {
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

  pub(super) fn valid_osc_str(raw: &[u8]) -> Option<&str> {
    let text = str::from_utf8(raw).ok()?;
    if text.chars().any(|c| ('\u{0080}'..='\u{009F}').contains(&c)) {
      return None;
    }
    Some(text)
  }

  pub(super) fn exec_osc(&mut self, screen: &mut Screen, reply: &mut Vec<u8>) {
    {
      let raw = self.osc_buf.as_slice();
      let (kind, body_opt) = match raw.iter().position(|&b| b == b';') {
        Some(sep) => (&raw[..sep], Some(&raw[sep + 1..])),
        None => (raw, None),
      };
      match kind {
        b"0" | b"2" => {
          if let Some(body) = body_opt
            && let Some(title) = Self::valid_osc_str(body)
          {
            screen.title.clear();
            screen.title.push_str(title);
            screen.title_rev = screen.title_rev.wrapping_add(1);
          }
        }
        b"112" if body_opt.is_none_or(<[u8]>::is_empty) => screen.push_osc(raw.to_vec()),
        b"10" if body_opt == Some(&b"?"[..]) => {
          reply.extend_from_slice(b"\x1b]10;rgb:ffff/ffff/ffff\x1b\\");
        }
        b"11" if body_opt == Some(&b"?"[..]) => {
          reply.extend_from_slice(b"\x1b]11;rgb:0000/0000/0000\x1b\\");
        }
        // Drop `OSC 8` (active hyperlink brush) and `OSC 133` (semantic prompt markers): `osc_li`
        // flushes out-of-band before `render_ansi`, so `OSC 8` would dangle across frames and
        // `133;A`/`133;L` trigger cursor-mutating freshlines on the outer alt-screen.
        b"7" | b"9" if body_opt.is_some_and(|b| Self::valid_osc_str(b).is_some()) => {
          screen.push_osc(raw.to_vec());
        }
        b"12" if body_opt.is_some_and(|b| b != b"?" && Self::valid_osc_str(b).is_some()) => {
          screen.push_osc(raw.to_vec());
        }
        b"52"
          if body_opt.is_some_and(|b| {
            b != b"?" && !b.ends_with(b";?") && Self::valid_osc_str(b).is_some()
          }) =>
        {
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
}
