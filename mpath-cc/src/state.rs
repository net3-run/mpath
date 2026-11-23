use mpath_codec::{Decode, Encode, Error as CodecError, Reader, Result, Writer};

/// Phase of the controller state machine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum CongestionState {
  #[default]
  SlowStart = 0,
  CongestionAvoidance = 1,
  Recovery = 2,
  ProbeBw = 3,
  ProbeRtt = 4,
  Fixed = 5,
}

impl CongestionState {
  #[inline]
  #[must_use]
  pub const fn as_u8(self) -> u8 {
    self as u8
  }

  #[inline]
  #[must_use]
  pub const fn from_u8(value: u8) -> Option<Self> {
    match value {
      0 => Some(Self::SlowStart),
      1 => Some(Self::CongestionAvoidance),
      2 => Some(Self::Recovery),
      3 => Some(Self::ProbeBw),
      4 => Some(Self::ProbeRtt),
      5 => Some(Self::Fixed),
      _ => None,
    }
  }
}

impl Encode for CongestionState {
  fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
    w.u8(*self as u8)
  }
}

impl<'de> Decode<'de> for CongestionState {
  fn decode(r: &mut Reader<'de>) -> Result<Self> {
    Self::from_u8(r.u8()?).ok_or(CodecError::Enum)
  }
}
