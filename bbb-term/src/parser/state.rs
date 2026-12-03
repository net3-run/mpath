pub(super) mod vt_state {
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
pub(super) mod vt_act {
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
