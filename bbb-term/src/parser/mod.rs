use fearless_simd::{Level, Simd, dispatch};
use memchr::memchr2;

use crate::{
  bufencode::{Utf8Acc, Utf8Step},
  grid::Screen,
};

mod csi;
mod csi_class;
mod dfa;
mod exec;
mod fast;
mod scan;
mod state;

use dfa::DFA;
use scan::{SgrState, find_non_printable_ascii};
use state::{vt_act, vt_state};

const MAX_PARAM_CNT: usize = 32;
/// Longest SGR byte sequence remembered for the repeated-sequence fast path.
const SGR_CACHE_MAX: usize = 32;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct CsiParam {
  val: u16,
  is_sub: bool,
}

/// Paul Williams VT500 single-pass DFA parser with SIMD printable/UTF-8/OSC scanning
/// and incremental UTF-8 accumulator.
#[derive(Clone, Debug)]
pub struct VtParser {
  simd_level: Level,
  /// Current DFA state, one of the [`vt_state`] indices.
  state: u8,
  utf8: Utf8Acc,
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
  /// Raw bytes of the last complete SGR sequence that was parsed.
  sgr_cache: [u8; SGR_CACHE_MAX],
  sgr_len: u8,
  /// Rendition before and after that sequence. A repeat is a no-op when the current rendition
  /// still matches `sgr_pre`, so it can be skipped without re-parsing.
  sgr_pre: SgrState,
  sgr_post: SgrState,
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
      state: vt_state::GROUND,
      utf8: Utf8Acc::default(),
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
      sgr_cache: [0; SGR_CACHE_MAX],
      sgr_len: 0,
      sgr_pre: (0, 0, 0, 0),
      sgr_post: (0, 0, 0, 0),
    }
  }

  /// Feeds raw PTY bytes into `screen`, appending any terminal DSR responses to `reply`.
  pub fn feed(&mut self, data: &[u8], screen: &mut Screen, reply: &mut Vec<u8>) {
    // Resolve the SIMD level once per chunk so every scanned run stays monomorphic.
    dispatch!(self.simd_level, simd => self.feed_simd(simd, data, screen, reply));
  }

  #[inline]
  fn feed_simd<S: Simd>(&mut self, simd: S, data: &[u8], screen: &mut Screen, reply: &mut Vec<u8>) {
    let n = data.len();
    let mut i = 0usize;
    while i < n {
      if self.state == vt_state::GROUND {
        if self.utf8.is_pending() {
          let b = data[i];
          i += 1;
          match self.utf8.push_cont(b) {
            Utf8Step::Pending => continue,
            Utf8Step::Complete(ch_opt) => {
              if let Some(ch) = ch_opt {
                screen.put_char(ch);
              }
              continue;
            }
            Utf8Step::InvalidLead => {
              if b >= 0x80 {
                // Invalid C1 8-bit control / bare byte is skipped cleanly to resync.
                let _ = self.utf8.start(b);
                continue;
              }
              // A stray ASCII byte after a broken lead is dispatched as usual.
              self.step(b, data, &mut i, screen, reply);
              continue;
            }
          }
        }
        // Check for a CSI first: feeding the escape byte to the SIMD printable scan would only
        // teach us that it is non-printable, once per colour/mode sequence on every TUI line.
        if data[i] == 0x1B && i + 1 < n && data[i + 1] == b'[' {
          i = self.fast_csi(data, i, screen, reply);
          continue;
        }
        let ascii_len = find_non_printable_ascii(simd, &data[i..]);
        if ascii_len > 0 {
          screen.put_ascii_run(&data[i..i + ascii_len]);
          i += ascii_len;
        }
        let lf_start = i;
        while i < n {
          match data[i] {
            b'\r' => {
              screen.cursor.col = 0;
              screen.cursor.wrap_pending = false;
            }
            b'\n' => screen.linefeed(),
            _ => break,
          }
          i += 1;
        }
        if i > lf_start {
          // A newline usually ends a line: rescan for the next printable run instead of
          // stepping its first byte through the DFA one at a time.
          continue;
        }
        if i < n && data[i] >= 0x80 {
          let u_start = i;
          i += 1;
          while i < n && data[i] >= 0x80 {
            i += 1;
          }
          match str::from_utf8(&data[u_start..i]) {
            Ok(s) => {
              screen.put_utf8_run(s);
              continue;
            }
            Err(err) if err.valid_up_to() > 0 => {
              let valid = err.valid_up_to();
              // SAFETY: `Utf8Error::valid_up_to()` guarantees UTF-8 validity of the prefix.
              let s = unsafe { str::from_utf8_unchecked(&data[u_start..u_start + valid]) };
              screen.put_utf8_run(s);
              i = u_start + valid;
            }
            Err(_) => i = u_start,
          }
        }
        if i >= n {
          break;
        }
        if data[i] == 0x1B && i + 1 < n && data[i + 1] == b'[' {
          i = self.fast_csi(data, i, screen, reply);
          continue;
        }
      }
      let b = data[i];
      i += 1;
      self.step(b, data, &mut i, screen, reply);
    }
  }

  /// Runs the DFA for one byte the bulk scanners did not consume.
  #[inline]
  fn step(&mut self, b: u8, data: &[u8], i: &mut usize, screen: &mut Screen, reply: &mut Vec<u8>) {
    // An ESC inside an OSC string is either ST (`ESC \`) or an aborted string that resumes in
    // `Escape`; DCS latches the same flag while discarding.
    match self.state {
      vt_state::OSC_STRING if self.osc_esc => {
        self.osc_esc = false;
        if b == b'\\' {
          self.exec_osc(screen, reply);
          self.state = vt_state::GROUND;
          return;
        }
        self.clear_seq();
        self.state = vt_state::ESCAPE;
        // Re-process `b` in `Escape` so `\x1b]...\x1b[0m` is not truncated.
        *i -= 1;
        return;
      }
      vt_state::DCS_IGNORE if self.osc_esc => {
        self.osc_esc = false;
        if b == b'\\' || b == 0x07 {
          self.state = vt_state::GROUND;
        } else if b == 0x1B {
          self.osc_esc = true;
        }
        return;
      }
      _ => {}
    }
    let entry = DFA[usize::from(self.state) * 256 + usize::from(b)];
    self.state = (entry >> 8) as u8;
    match (entry & 0xFF) as u8 {
      vt_act::NOP => {}
      vt_act::PRINT => screen.put_ascii_run(&data[*i - 1..*i]),
      vt_act::C0 => Self::exec_c0(b, screen),
      vt_act::ESC_CLEAR => self.clear_seq(),
      vt_act::CSI_ENTRY => self.clear_seq(),
      vt_act::OSC_INTRO => {
        self.osc_buf.clear();
        self.osc_esc = false;
      }
      vt_act::DCS_INTRO => self.osc_esc = false,
      vt_act::ESC_INTERM => self.interm = b,
      vt_act::ESC_FINAL => Self::exec_esc(b, screen),
      vt_act::CHARSET => match self.interm {
        b'(' => screen.set_charset(0, b),
        b')' => screen.set_charset(1, b),
        _ => {}
      },
      vt_act::DIGIT_FIRST => {
        self.cur_param = u16::from(b - b'0');
        self.has_cur_param = true;
        self.trailing_sep = false;
      }
      vt_act::DIGIT => {
        self.cur_param = self
          .cur_param
          .saturating_mul(10)
          .saturating_add(u16::from(b - b'0'));
        self.has_cur_param = true;
        self.trailing_sep = false;
      }
      vt_act::SEP => self.push_sep_param(false),
      vt_act::SEP_SUB => self.push_sep_param(true),
      vt_act::PRIVATE => self.private_prefix = b,
      vt_act::CSI_INTERM => self.interm = b,
      vt_act::CSI_INTERM_FLUSH => {
        self.flush_cur_param();
        self.interm = b;
      }
      vt_act::CSI_FINAL => self.exec_csi(b, screen, reply),
      vt_act::CSI_FINAL_FLUSH => {
        self.flush_cur_param();
        self.exec_csi(b, screen, reply);
      }
      vt_act::OSC_END => self.exec_osc(screen, reply),
      vt_act::OSC_ESC => self.osc_esc = true,
      vt_act::OSC_BULK => self.osc_bulk(b, data, i),
      vt_act::DCS_END => {}
      vt_act::DCS_ESC => self.osc_esc = true,
      vt_act::DCS_BULK => {
        if *i < data.len() {
          let rest = &data[*i..];
          if let Some(off) = memchr2(0x07, 0x1B, rest) {
            *i += off + 1;
            if rest[off] == 0x1B {
              self.osc_esc = true;
            } else {
              self.osc_esc = false;
              self.state = vt_state::GROUND;
            }
          } else {
            *i = data.len();
          }
        }
      }
      vt_act::UTF8_LEAD => {
        let _ = self.utf8.start(b);
      }
      _ => {}
    }
  }
}
