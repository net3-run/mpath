use super::Screen;

/// Maps a GL byte to its DEC Special Graphics glyph (`ESC ( 0`); other bytes pass through.
#[must_use]
#[inline]
fn dec_special(b: u8) -> char {
  match b {
    b'_' => ' ',
    b'`' => '◆',
    b'a' => '▒',
    b'b' => '␉',
    b'c' => '␌',
    b'd' => '␍',
    b'e' => '␊',
    b'f' => '°',
    b'g' => '±',
    b'h' => '␤',
    b'i' => '␋',
    b'j' => '┘',
    b'k' => '┐',
    b'l' => '┌',
    b'm' => '└',
    b'n' => '┼',
    b'o' => '⎺',
    b'p' => '⎻',
    b'q' => '─',
    b'r' => '⎼',
    b's' => '⎽',
    b't' => '├',
    b'u' => '┤',
    b'v' => '┴',
    b'w' => '┬',
    b'x' => '│',
    b'y' => '≤',
    b'z' => '≥',
    b'{' => 'π',
    b'|' => '≠',
    b'}' => '£',
    b'~' => '·',
    _ => b as char,
  }
}

impl Screen {
  /// Whether the invoked GL charset is DEC Special Graphics.
  #[must_use]
  #[inline]
  pub fn gl_graphics(&self) -> bool {
    self.charset_li[usize::from(self.gl)] == 0
  }

  /// Maps one byte through the invoked GL charset.
  #[must_use]
  #[inline]
  pub fn map_gl(&self, b: u8) -> char {
    if self.gl_graphics() {
      dec_special(b)
    } else {
      char::from(b)
    }
  }

  /// Designates G0 (`slot == 0`) or G1 (`slot == 1`) as ASCII (`1`) or DEC graphics (`0`).
  pub fn set_charset(&mut self, slot: u8, designator: u8) {
    if let Some(slot) = self.charset_li.get_mut(usize::from(slot)) {
      *slot = u8::from(designator != b'0');
    }
  }

  /// Invokes G1 (`SO`) or G0 (`SI`) as GL.
  #[inline]
  pub fn select_gl(&mut self, g1: bool) {
    self.gl = u8::from(g1);
  }
}
