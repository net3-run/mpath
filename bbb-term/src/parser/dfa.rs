use super::state::{vt_act, vt_state};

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

pub(super) static DFA: [u16; vt_state::COUNT * 256] = build_dfa();
