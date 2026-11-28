use fearless_simd::{Level, Simd, SimdBase, dispatch, u8x16, u8x32};
use memchr::memchr2;

use crate::{
  bufencode::{Utf8Acc, Utf8Step, push_u16_dec},
  cell::{Color, attr},
  grid::{Cursor, Screen, term_mode},
};

const MAX_PARAM_CNT: usize = 32;
const MAX_OSC_LEN: usize = 128 * 1024;
const OSC_RETAIN_CAP: usize = 4096;
/// Longest SGR byte sequence remembered for the repeated-sequence fast path.
const SGR_CACHE_MAX: usize = 32;

/// The rendition bits an SGR sequence can change, packed for cheap comparison.
type SgrState = (u32, u32, u32, u16);

#[inline]
fn sgr_state(cursor: &Cursor) -> SgrState {
  (cursor.fg, cursor.bg, cursor.ul, cursor.attr)
}

#[inline]
fn set_sgr_state(cursor: &mut Cursor, (fg, bg, ul, attr): SgrState) {
  cursor.fg = fg;
  cursor.bg = bg;
  cursor.ul = ul;
  cursor.attr = attr;
}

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
fn find_non_printable_ascii<S: Simd>(simd: S, data: &[u8]) -> usize {
  if data.len() < 16 {
    let mut i = 0usize;
    while i < data.len() && data[i] >= 0x20 && data[i] < 0x7F {
      i += 1;
    }
    return i;
  }
  if data.len() < 32 {
    return find_non_printable_ascii_simd16(simd, data);
  }
  find_non_printable_ascii_simd(simd, data)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct CsiParam {
  val: u16,
  is_sub: bool,
}

/// Parser states, indexed by the DFA table.
mod vt_state {
  pub const GROUND: u8 = 0;
  pub const ESCAPE: u8 = 1;
  pub const ESCAPE_INTERMEDIATE: u8 = 2;
  pub const CSI_ENTRY: u8 = 3;
  pub const CSI_PARAM: u8 = 4;
  pub const CSI_INTERMEDIATE: u8 = 5;
  pub const CSI_IGNORE: u8 = 6;
  pub const OSC_STRING: u8 = 7;
  pub const DCS_IGNORE: u8 = 8;
  pub const COUNT: usize = 9;
}

/// Actions the DFA can request; the parser runs the matching handler.
mod vt_act {
  pub const NOP: u8 = 0;
  pub const PRINT: u8 = 1;
  pub const C0: u8 = 2;
  pub const ESC_CLEAR: u8 = 3;
  pub const CSI_ENTRY: u8 = 4;
  pub const OSC_INTRO: u8 = 5;
  pub const DCS_INTRO: u8 = 6;
  pub const ESC_INTERM: u8 = 7;
  pub const ESC_FINAL: u8 = 8;
  pub const CHARSET: u8 = 9;
  pub const DIGIT_FIRST: u8 = 10;
  pub const DIGIT: u8 = 11;
  pub const SEP: u8 = 12;
  pub const SEP_SUB: u8 = 13;
  pub const PRIVATE: u8 = 14;
  pub const CSI_INTERM: u8 = 15;
  pub const CSI_INTERM_FLUSH: u8 = 16;
  pub const CSI_FINAL: u8 = 17;
  pub const CSI_FINAL_FLUSH: u8 = 18;
  pub const OSC_END: u8 = 19;
  pub const OSC_ESC: u8 = 20;
  pub const OSC_BULK: u8 = 21;
  pub const DCS_END: u8 = 22;
  pub const DCS_ESC: u8 = 23;
  pub const DCS_BULK: u8 = 24;
  pub const UTF8_LEAD: u8 = 25;
}

/// Compile-time Paul Williams VT500 state table: `[state][byte] = (next_state << 8) | action`.
///
/// Every control byte, parameter byte and final byte is resolved by one 4.5 KiB lookup instead of
/// a nested `match` cascade; printable runs never reach the table because the Ground state scans
/// them with SIMD first.
const fn build_dfa() -> [u16; vt_state::COUNT * 256] {
  const fn set(
    tab: &mut [u16; vt_state::COUNT * 256],
    state: usize,
    lo: usize,
    hi: usize,
    next: u8,
    act: u8,
  ) {
    let mut b = lo;
    while b <= hi {
      tab[state * 256 + b] = ((next as u16) << 8) | act as u16;
      b += 1;
    }
  }
  let mut t = [0u16; vt_state::COUNT * 256];
  // Ground: printable runs are bulk-scanned, so single bytes here are controls or UTF-8 leads.
  set(
    &mut t,
    vt_state::GROUND as usize,
    0x00,
    0x1B,
    vt_state::GROUND,
    vt_act::C0,
  );
  set(
    &mut t,
    vt_state::GROUND as usize,
    0x1C,
    0x1F,
    vt_state::GROUND,
    vt_act::C0,
  );
  set(
    &mut t,
    vt_state::GROUND as usize,
    0x20,
    0x7E,
    vt_state::GROUND,
    vt_act::PRINT,
  );
  set(
    &mut t,
    vt_state::GROUND as usize,
    0x7F,
    0x7F,
    vt_state::GROUND,
    vt_act::C0,
  );
  set(
    &mut t,
    vt_state::GROUND as usize,
    0x80,
    0xFF,
    vt_state::GROUND,
    vt_act::UTF8_LEAD,
  );
  set(
    &mut t,
    vt_state::GROUND as usize,
    0x1B,
    0x1B,
    vt_state::ESCAPE,
    vt_act::ESC_CLEAR,
  );

  // Escape.
  set(
    &mut t,
    vt_state::ESCAPE as usize,
    0x00,
    0x1A,
    vt_state::ESCAPE,
    vt_act::C0,
  );
  set(
    &mut t,
    vt_state::ESCAPE as usize,
    0x1B,
    0x1B,
    vt_state::ESCAPE,
    vt_act::ESC_CLEAR,
  );
  set(
    &mut t,
    vt_state::ESCAPE as usize,
    0x1C,
    0x1F,
    vt_state::ESCAPE,
    vt_act::C0,
  );
  set(
    &mut t,
    vt_state::ESCAPE as usize,
    0x20,
    0x2F,
    vt_state::ESCAPE_INTERMEDIATE,
    vt_act::ESC_INTERM,
  );
  set(
    &mut t,
    vt_state::ESCAPE as usize,
    0x30,
    0x7E,
    vt_state::GROUND,
    vt_act::ESC_FINAL,
  );
  set(
    &mut t,
    vt_state::ESCAPE as usize,
    0x7F,
    0xFF,
    vt_state::GROUND,
    vt_act::NOP,
  );
  set(
    &mut t,
    vt_state::ESCAPE as usize,
    b'[' as usize,
    b'[' as usize,
    vt_state::CSI_ENTRY,
    vt_act::CSI_ENTRY,
  );
  set(
    &mut t,
    vt_state::ESCAPE as usize,
    b']' as usize,
    b']' as usize,
    vt_state::OSC_STRING,
    vt_act::OSC_INTRO,
  );
  set(
    &mut t,
    vt_state::ESCAPE as usize,
    b'P' as usize,
    b'P' as usize,
    vt_state::DCS_IGNORE,
    vt_act::DCS_INTRO,
  );
  set(
    &mut t,
    vt_state::ESCAPE as usize,
    b'^' as usize,
    b'^' as usize,
    vt_state::DCS_IGNORE,
    vt_act::DCS_INTRO,
  );
  set(
    &mut t,
    vt_state::ESCAPE as usize,
    b'_' as usize,
    b'_' as usize,
    vt_state::DCS_IGNORE,
    vt_act::DCS_INTRO,
  );
  set(
    &mut t,
    vt_state::ESCAPE as usize,
    b'X' as usize,
    b'X' as usize,
    vt_state::DCS_IGNORE,
    vt_act::DCS_INTRO,
  );

  // Escape with an intermediate: the next byte selects the charset or is dropped.
  set(
    &mut t,
    vt_state::ESCAPE_INTERMEDIATE as usize,
    0x00,
    0x1A,
    vt_state::ESCAPE_INTERMEDIATE,
    vt_act::C0,
  );
  set(
    &mut t,
    vt_state::ESCAPE_INTERMEDIATE as usize,
    0x1B,
    0x1B,
    vt_state::ESCAPE,
    vt_act::ESC_CLEAR,
  );
  set(
    &mut t,
    vt_state::ESCAPE_INTERMEDIATE as usize,
    0x1C,
    0x1F,
    vt_state::ESCAPE_INTERMEDIATE,
    vt_act::C0,
  );
  set(
    &mut t,
    vt_state::ESCAPE_INTERMEDIATE as usize,
    0x20,
    0x2F,
    vt_state::ESCAPE_INTERMEDIATE,
    vt_act::NOP,
  );
  set(
    &mut t,
    vt_state::ESCAPE_INTERMEDIATE as usize,
    0x30,
    0xFF,
    vt_state::GROUND,
    vt_act::CHARSET,
  );

  // CSI entry: the first parameter byte or private prefix.
  set(
    &mut t,
    vt_state::CSI_ENTRY as usize,
    0x00,
    0x1A,
    vt_state::CSI_ENTRY,
    vt_act::C0,
  );
  set(
    &mut t,
    vt_state::CSI_ENTRY as usize,
    0x1B,
    0x1B,
    vt_state::ESCAPE,
    vt_act::ESC_CLEAR,
  );
  set(
    &mut t,
    vt_state::CSI_ENTRY as usize,
    0x1C,
    0x1F,
    vt_state::CSI_ENTRY,
    vt_act::C0,
  );
  set(
    &mut t,
    vt_state::CSI_ENTRY as usize,
    0x20,
    0x2F,
    vt_state::CSI_INTERMEDIATE,
    vt_act::CSI_INTERM,
  );
  set(
    &mut t,
    vt_state::CSI_ENTRY as usize,
    0x30,
    0x39,
    vt_state::CSI_PARAM,
    vt_act::DIGIT_FIRST,
  );
  set(
    &mut t,
    vt_state::CSI_ENTRY as usize,
    b';' as usize,
    b';' as usize,
    vt_state::CSI_PARAM,
    vt_act::SEP,
  );
  set(
    &mut t,
    vt_state::CSI_ENTRY as usize,
    b':' as usize,
    b':' as usize,
    vt_state::CSI_PARAM,
    vt_act::SEP_SUB,
  );
  set(
    &mut t,
    vt_state::CSI_ENTRY as usize,
    0x3C,
    0x3F,
    vt_state::CSI_PARAM,
    vt_act::PRIVATE,
  );
  set(
    &mut t,
    vt_state::CSI_ENTRY as usize,
    0x40,
    0x7E,
    vt_state::GROUND,
    vt_act::CSI_FINAL,
  );
  set(
    &mut t,
    vt_state::CSI_ENTRY as usize,
    0x7F,
    0xFF,
    vt_state::CSI_ENTRY,
    vt_act::NOP,
  );

  // CSI parameters.
  set(
    &mut t,
    vt_state::CSI_PARAM as usize,
    0x00,
    0x1A,
    vt_state::CSI_PARAM,
    vt_act::C0,
  );
  set(
    &mut t,
    vt_state::CSI_PARAM as usize,
    0x1B,
    0x1B,
    vt_state::ESCAPE,
    vt_act::ESC_CLEAR,
  );
  set(
    &mut t,
    vt_state::CSI_PARAM as usize,
    0x1C,
    0x1F,
    vt_state::CSI_PARAM,
    vt_act::C0,
  );
  set(
    &mut t,
    vt_state::CSI_PARAM as usize,
    0x20,
    0x2F,
    vt_state::CSI_INTERMEDIATE,
    vt_act::CSI_INTERM_FLUSH,
  );
  set(
    &mut t,
    vt_state::CSI_PARAM as usize,
    0x30,
    0x39,
    vt_state::CSI_PARAM,
    vt_act::DIGIT,
  );
  set(
    &mut t,
    vt_state::CSI_PARAM as usize,
    b';' as usize,
    b';' as usize,
    vt_state::CSI_PARAM,
    vt_act::SEP,
  );
  set(
    &mut t,
    vt_state::CSI_PARAM as usize,
    b':' as usize,
    b':' as usize,
    vt_state::CSI_PARAM,
    vt_act::SEP_SUB,
  );
  set(
    &mut t,
    vt_state::CSI_PARAM as usize,
    0x3C,
    0x3F,
    vt_state::CSI_IGNORE,
    vt_act::NOP,
  );
  set(
    &mut t,
    vt_state::CSI_PARAM as usize,
    0x40,
    0x7E,
    vt_state::GROUND,
    vt_act::CSI_FINAL_FLUSH,
  );
  set(
    &mut t,
    vt_state::CSI_PARAM as usize,
    0x7F,
    0xFF,
    vt_state::CSI_PARAM,
    vt_act::NOP,
  );

  // CSI intermediate bytes.
  set(
    &mut t,
    vt_state::CSI_INTERMEDIATE as usize,
    0x00,
    0x1A,
    vt_state::CSI_INTERMEDIATE,
    vt_act::C0,
  );
  set(
    &mut t,
    vt_state::CSI_INTERMEDIATE as usize,
    0x1B,
    0x1B,
    vt_state::ESCAPE,
    vt_act::ESC_CLEAR,
  );
  set(
    &mut t,
    vt_state::CSI_INTERMEDIATE as usize,
    0x1C,
    0x1F,
    vt_state::CSI_INTERMEDIATE,
    vt_act::C0,
  );
  set(
    &mut t,
    vt_state::CSI_INTERMEDIATE as usize,
    0x20,
    0x3F,
    vt_state::CSI_IGNORE,
    vt_act::NOP,
  );
  set(
    &mut t,
    vt_state::CSI_INTERMEDIATE as usize,
    0x40,
    0x7E,
    vt_state::GROUND,
    vt_act::CSI_FINAL,
  );
  set(
    &mut t,
    vt_state::CSI_INTERMEDIATE as usize,
    0x7F,
    0xFF,
    vt_state::CSI_INTERMEDIATE,
    vt_act::NOP,
  );

  // CSI ignore: swallow everything up to the final byte.
  set(
    &mut t,
    vt_state::CSI_IGNORE as usize,
    0x00,
    0x1A,
    vt_state::CSI_IGNORE,
    vt_act::C0,
  );
  set(
    &mut t,
    vt_state::CSI_IGNORE as usize,
    0x1B,
    0x1B,
    vt_state::ESCAPE,
    vt_act::ESC_CLEAR,
  );
  set(
    &mut t,
    vt_state::CSI_IGNORE as usize,
    0x1C,
    0x1F,
    vt_state::CSI_IGNORE,
    vt_act::C0,
  );
  set(
    &mut t,
    vt_state::CSI_IGNORE as usize,
    0x40,
    0x7E,
    vt_state::GROUND,
    vt_act::NOP,
  );
  set(
    &mut t,
    vt_state::CSI_IGNORE as usize,
    0x7F,
    0xFF,
    vt_state::CSI_IGNORE,
    vt_act::NOP,
  );
  set(
    &mut t,
    vt_state::CSI_IGNORE as usize,
    0x20,
    0x3F,
    vt_state::CSI_IGNORE,
    vt_act::NOP,
  );

  // OSC string: bulk-scanned up to BEL or ESC.
  set(
    &mut t,
    vt_state::OSC_STRING as usize,
    0x00,
    0x06,
    vt_state::OSC_STRING,
    vt_act::OSC_BULK,
  );
  set(
    &mut t,
    vt_state::OSC_STRING as usize,
    0x07,
    0x07,
    vt_state::GROUND,
    vt_act::OSC_END,
  );
  set(
    &mut t,
    vt_state::OSC_STRING as usize,
    0x08,
    0x1A,
    vt_state::OSC_STRING,
    vt_act::OSC_BULK,
  );
  set(
    &mut t,
    vt_state::OSC_STRING as usize,
    0x1B,
    0x1B,
    vt_state::OSC_STRING,
    vt_act::OSC_ESC,
  );
  set(
    &mut t,
    vt_state::OSC_STRING as usize,
    0x1C,
    0xFF,
    vt_state::OSC_STRING,
    vt_act::OSC_BULK,
  );

  // DCS: everything is discarded, bulk-scanned up to ST/BEL.
  set(
    &mut t,
    vt_state::DCS_IGNORE as usize,
    0x00,
    0x06,
    vt_state::DCS_IGNORE,
    vt_act::DCS_BULK,
  );
  set(
    &mut t,
    vt_state::DCS_IGNORE as usize,
    0x07,
    0x07,
    vt_state::GROUND,
    vt_act::DCS_END,
  );
  set(
    &mut t,
    vt_state::DCS_IGNORE as usize,
    0x08,
    0x1A,
    vt_state::DCS_IGNORE,
    vt_act::DCS_BULK,
  );
  set(
    &mut t,
    vt_state::DCS_IGNORE as usize,
    0x1B,
    0x1B,
    vt_state::DCS_IGNORE,
    vt_act::DCS_ESC,
  );
  set(
    &mut t,
    vt_state::DCS_IGNORE as usize,
    0x1C,
    0xFF,
    vt_state::DCS_IGNORE,
    vt_act::DCS_BULK,
  );
  t
}

static DFA: [u16; vt_state::COUNT * 256] = build_dfa();

/// Byte classes for the CSI fast scanner: printable parameters, separators, intermediates, finals.
const fn build_csi_class() -> [u8; 256] {
  const STOP: u8 = 0;
  const DIGIT: u8 = 1;
  const SEP: u8 = 2;
  const SEP_SUB: u8 = 3;
  const INTERM: u8 = 4;
  const FINAL: u8 = 5;
  const PRIVATE: u8 = 6;
  let mut t = [STOP; 256];
  let mut b = 0x20;
  while b <= 0x2F {
    t[b] = INTERM;
    b += 1;
  }
  while b <= 0x39 {
    t[b] = DIGIT;
    b += 1;
  }
  t[b';' as usize] = SEP;
  t[b':' as usize] = SEP_SUB;
  let mut b = 0x3C;
  while b <= 0x3F {
    t[b] = PRIVATE;
    b += 1;
  }
  let mut b = 0x40;
  while b <= 0x7E {
    t[b] = FINAL;
    b += 1;
  }
  t
}

static CSI_CLASS: [u8; 256] = build_csi_class();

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
              // SAFETY: `Utf8Error::valid_up_to()` guarantees prefix UTF-8 validity.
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

  /// Appends one OSC body byte and then consumes the rest of the body in one memory scan.
  fn osc_bulk(&mut self, b: u8, data: &[u8], i: &mut usize) {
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

  /// Scans `ESC [ params final` in one pass, accumulating parameters straight from the bytes.
  ///
  /// Returns the index the main loop must resume at. A control byte aborts the scan with the
  /// state left on [`vt_state::CSI_PARAM`] so the DFA still executes it where it belongs.
  fn fast_csi(
    &mut self,
    data: &[u8],
    esc_idx: usize,
    screen: &mut Screen,
    reply: &mut Vec<u8>,
  ) -> usize {
    // Repeated identical SGR sequences are the norm in TUI output: a window redraws the same
    // colour prefix on every line. When the exact bytes are still cached and the rendition has
    // not moved since they were parsed, applying them again cannot change anything, so the whole
    // parameter scan collapses into one memcmp.
    if self.sgr_len != 0 {
      let len = usize::from(self.sgr_len);
      if data.len() >= esc_idx + len
        && data[esc_idx..esc_idx + len] == self.sgr_cache[..len]
        && sgr_state(&screen.cursor) == self.sgr_pre
      {
        set_sgr_state(&mut screen.cursor, self.sgr_post);
        return esc_idx + len;
      }
    }
    // Single-purpose sequences that dominate real traffic; skip the param machinery entirely.
    match &data[esc_idx..] {
      [0x1B, b'[', b'0', b'm', ..] | [0x1B, b'[', b'm', ..] => {
        let len = if data[esc_idx + 2] == b'0' { 4 } else { 3 };
        screen.cursor.reset_sgr();
        return esc_idx + len;
      }
      [0x1B, b'[', b'K', ..] => {
        screen.erase_line(0);
        return esc_idx + 3;
      }
      [0x1B, b'[', b'2', b'J', ..] => {
        screen.erase_display(2);
        return esc_idx + 4;
      }
      [0x1B, b'[', b'H', ..] => {
        screen.move_to(0, 0, true);
        return esc_idx + 3;
      }
      _ => {}
    }
    let n = data.len();
    let mut j = esc_idx + 2;
    self.clear_seq();
    if j >= n {
      self.state = vt_state::CSI_ENTRY;
      return j;
    }
    let mut b = data[j];
    if (0x3C..=0x3F).contains(&b) {
      self.private_prefix = b;
      j += 1;
      if j >= n {
        self.state = vt_state::CSI_PARAM;
        return j;
      }
      b = data[j];
    }
    if CSI_CLASS[usize::from(b)] == 0 {
      // C0, DEL or a high byte: the DFA owns this byte and stays in entry state.
      self.state = vt_state::CSI_ENTRY;
      return j;
    }
    loop {
      match CSI_CLASS[usize::from(b)] {
        0 => {
          // DEL and high bytes are ignored, but a control byte or ESC must run in the DFA.
          if b >= 0x80 || b == 0x7F {
            j += 1;
            if j >= n {
              self.state = vt_state::CSI_PARAM;
              return j;
            }
            b = data[j];
            continue;
          }
          self.state = vt_state::CSI_PARAM;
          return j;
        }
        1 => {
          self.cur_param = self
            .cur_param
            .saturating_mul(10)
            .saturating_add(u16::from(b - b'0'));
          self.has_cur_param = true;
          self.trailing_sep = false;
        }
        2 => self.push_sep_param(false),
        3 => self.push_sep_param(true),
        4 => {
          self.flush_cur_param();
          self.interm = b;
          j += 1;
          loop {
            if j >= n {
              self.state = vt_state::CSI_INTERMEDIATE;
              return j;
            }
            let c = data[j];
            match CSI_CLASS[usize::from(c)] {
              0 => {
                if c >= 0x80 || c == 0x7F {
                  j += 1;
                  continue;
                }
                self.state = vt_state::CSI_INTERMEDIATE;
                return j;
              }
              4 | 6 => {
                self.state = vt_state::CSI_IGNORE;
                return j;
              }
              5 => {
                self.exec_csi(c, screen, reply);
                self.state = vt_state::GROUND;
                return j + 1;
              }
              _ => {
                self.state = vt_state::CSI_IGNORE;
                return j;
              }
            }
          }
        }
        5 => {
          let cacheable = b == b'm' && self.private_prefix == 0 && j + 1 - esc_idx <= SGR_CACHE_MAX;
          let pre = sgr_state(&screen.cursor);
          self.flush_cur_param();
          self.exec_csi(b, screen, reply);
          if cacheable {
            let seq = &data[esc_idx..=j];
            self.sgr_cache[..seq.len()].copy_from_slice(seq);
            self.sgr_len = seq.len() as u8;
            self.sgr_pre = pre;
            self.sgr_post = sgr_state(&screen.cursor);
          }
          self.state = vt_state::GROUND;
          return j + 1;
        }
        _ => {
          // A private marker after the parameter section starts is ignored like any other
          // invalid byte, but the sequence is dropped wholesale.
          self.state = vt_state::CSI_IGNORE;
          return j;
        }
      }
      j += 1;
      if j >= n {
        self.state = vt_state::CSI_PARAM;
        return j;
      }
      b = data[j];
    }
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
  fn push_sep_param(&mut self, next_is_sub: bool) {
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

  fn valid_osc_str(raw: &[u8]) -> Option<&str> {
    let text = str::from_utf8(raw).ok()?;
    if text.chars().any(|c| ('\u{0080}'..='\u{009F}').contains(&c)) {
      return None;
    }
    Some(text)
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
            push_dec_pair(reply, b"\x1b[?", base_row + 1, screen.cursor.col + 1, b"R");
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
        screen.delete_chars(self.param_or(0, 1));
      }
      b'@' => {
        screen.cursor.wrap_pending = false;
        screen.insert_chars(self.param_or(0, 1));
      }
      b'X' => {
        screen.cursor.wrap_pending = false;
        screen.erase_chars(self.param_or(0, 1));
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
          push_dec_pair(reply, b"\x1b[", base_row + 1, screen.cursor.col + 1, b"R");
        }
        _ => {}
      },
      _ => {}
    }
  }

  fn apply_sgr(&self, screen: &mut Screen) {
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

fn push_dec_pair(out: &mut Vec<u8>, prefix: &[u8], first: u16, second: u16, suffix: &[u8]) {
  out.extend_from_slice(prefix);
  push_u16_dec(out, first);
  out.push(b';');
  push_u16_dec(out, second);
  out.extend_from_slice(suffix);
}
