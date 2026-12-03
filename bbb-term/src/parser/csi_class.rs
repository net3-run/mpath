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

pub(super) static CSI_CLASS: [u8; 256] = build_csi_class();
