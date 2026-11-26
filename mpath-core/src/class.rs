use mpath_codec::{Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer};

/// Per-stream service class selecting the transmit lane of every packet.
///
/// The scheduler drains lanes in strict `Control > Highspeed > Smooth`
/// priority order; `Smooth` keeps a minimum anti-starvation floor. Every
/// physical path owns two congestion controllers (`Highspeed` and `Smooth`),
/// so switching the class of a live stream moves its future packets onto the
/// other engine without any connection-level renegotiation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum StreamClass {
  /// Handshake, directory and signaling traffic; served from the per-path
  /// control budget.
  Control = 0,
  /// Foreground bulk transfer on the aggressive lane.
  Highspeed = 1,
  /// Background sync on the delay-sensitive lane.
  Smooth = 2,
}

impl StreamClass {
  /// Congestion lane of the class; `Control` maps onto the `Highspeed` lane
  /// controller only for RTT bookkeeping and carries no data window.
  #[must_use]
  #[inline]
  pub const fn lane_high(self) -> bool {
    !matches!(self, Self::Smooth)
  }

  #[must_use]
  #[inline]
  pub const fn from_u8(v: u8) -> Option<Self> {
    match v {
      0 => Some(Self::Control),
      1 => Some(Self::Highspeed),
      2 => Some(Self::Smooth),
      _ => None,
    }
  }

  #[must_use]
  #[inline]
  pub const fn to_u8(self) -> u8 {
    self as u8
  }
}

impl Encode for StreamClass {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u8(self.to_u8())
  }
}

impl<'de> Decode<'de> for StreamClass {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Self::from_u8(r.u8()?).ok_or(CodecError::Enum)
  }
}
