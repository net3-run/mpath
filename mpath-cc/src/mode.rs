use mpath_codec::{Decode, Encode, Error as CodecError, Reader, Result, Writer};

/// Congestion controller selected for a logical path.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum CongestionMode {
  #[default]
  Highspeed = 0,
  Smooth = 1,
  Balanced = 2,
  Fixed = 3,
}

impl CongestionMode {
  #[inline]
  #[must_use]
  pub const fn as_u8(self) -> u8 {
    self as u8
  }

  #[inline]
  #[must_use]
  pub const fn from_u8(value: u8) -> Option<Self> {
    match value {
      0 => Some(Self::Highspeed),
      1 => Some(Self::Smooth),
      2 => Some(Self::Balanced),
      3 => Some(Self::Fixed),
      _ => None,
    }
  }
}

impl Encode for CongestionMode {
  fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
    w.u8(*self as u8)
  }
}

impl<'de> Decode<'de> for CongestionMode {
  fn decode(r: &mut Reader<'de>) -> Result<Self> {
    Self::from_u8(r.u8()?).ok_or(CodecError::Enum)
  }
}
