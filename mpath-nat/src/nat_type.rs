use mpath_codec::{Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer};

/// Nine-state NAT behavioral taxonomy aligned with RFC 5780 and stride prediction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum NatType {
  #[default]
  Unknown = 0,
  OpenInternet = 1,
  NoPat = 2,
  FullCone = 3,
  Restricted = 4,
  PortRestricted = 5,
  Symmetric = 6,
  SymUdpFirewall = 7,
  SymmetricEasyInc = 8,
  SymmetricEasyDec = 9,
}

impl NatType {
  #[must_use]
  #[inline]
  pub const fn as_u8(self) -> u8 {
    self as u8
  }

  #[must_use]
  #[inline]
  pub const fn from_u8(raw: u8) -> Option<Self> {
    match raw {
      0 => Some(Self::Unknown),
      1 => Some(Self::OpenInternet),
      2 => Some(Self::NoPat),
      3 => Some(Self::FullCone),
      4 => Some(Self::Restricted),
      5 => Some(Self::PortRestricted),
      6 => Some(Self::Symmetric),
      7 => Some(Self::SymUdpFirewall),
      8 => Some(Self::SymmetricEasyInc),
      9 => Some(Self::SymmetricEasyDec),
      _ => None,
    }
  }

  /// True for direct/public or 1:1 no-PAT nodes.
  #[must_use]
  #[inline]
  pub const fn is_open(self) -> bool {
    matches!(self, Self::OpenInternet | Self::NoPat)
  }

  /// True for cone-style NAT mappings (endpoint-independent mapping).
  #[must_use]
  #[inline]
  pub const fn is_cone(self) -> bool {
    matches!(
      self,
      Self::FullCone | Self::Restricted | Self::PortRestricted | Self::SymUdpFirewall
    )
  }

  /// True for predictable sequential symmetric NATs (`EasyInc` / `EasyDec`).
  #[must_use]
  #[inline]
  pub const fn is_easy_sym(self) -> bool {
    matches!(self, Self::SymmetricEasyInc | Self::SymmetricEasyDec)
  }

  /// True when outgoing UDP port mapping depends on destination tuple.
  #[must_use]
  #[inline]
  pub const fn is_symmetric(self) -> bool {
    matches!(
      self,
      Self::Symmetric | Self::SymmetricEasyInc | Self::SymmetricEasyDec
    )
  }
}

impl Encode for NatType {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u8(self.as_u8())
  }
}

impl<'de> Decode<'de> for NatType {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Self::from_u8(r.u8()?).ok_or(CodecError::Enum)
  }
}
