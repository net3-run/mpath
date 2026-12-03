use super::{
  SGR_CACHE_MAX, VtParser,
  csi_class::CSI_CLASS,
  scan::{set_sgr_state, sgr_state},
  state::vt_state,
};
use crate::grid::Screen;

impl VtParser {
  /// Scans `ESC [ params final` in one pass, accumulating parameters straight from the bytes.
  ///
  /// Returns the index the main loop must resume at. A control byte aborts the scan with the
  /// state left on [`vt_state::CSI_PARAM`] so the DFA still executes it where it belongs.
  pub(super) fn fast_csi(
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
}
