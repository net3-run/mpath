use mpath_nat::NatType;

/// Grouped UDP NAT behavioral class used for punch strategy selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum UdpNatClass {
  Open = 0,
  Cone = 1,
  EasySym = 2,
  HardSym = 3,
  Unknown = 4,
}

impl From<NatType> for UdpNatClass {
  fn from(nat: NatType) -> Self {
    if nat.is_open() {
      Self::Open
    } else if nat.is_cone() {
      Self::Cone
    } else if nat.is_easy_sym() {
      Self::EasySym
    } else if nat == NatType::Symmetric {
      Self::HardSym
    } else {
      Self::Unknown
    }
  }
}

/// Strategy selected to establish direct connectivity for a peer pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum PunchMethod {
  Direct = 0,
  Cone = 1,
  SymToCone = 2,
  BothEasySym = 3,
  TcpSimOpen = 4,
  RelayOnly = 5,
}

impl UdpNatClass {
  /// Decision matrix mapping `(local, remote)` NAT behaviors onto a punch strategy.
  #[must_use]
  pub const fn select_punch_method(self, remote: Self) -> PunchMethod {
    match (self, remote) {
      (Self::Open, Self::Open) => PunchMethod::Direct,
      (Self::Unknown, _) | (_, Self::Unknown) => PunchMethod::RelayOnly,
      (Self::Open, _) | (_, Self::Open) | (Self::Cone, Self::Cone) => PunchMethod::Cone,
      (Self::Cone, Self::EasySym | Self::HardSym) | (Self::EasySym | Self::HardSym, Self::Cone) => {
        PunchMethod::SymToCone
      }
      (Self::EasySym, Self::EasySym) => PunchMethod::BothEasySym,
      (Self::HardSym, Self::HardSym)
      | (Self::HardSym, Self::EasySym)
      | (Self::EasySym, Self::HardSym) => PunchMethod::RelayOnly,
    }
  }
}

/// Selects the optimal UDP traversal strategy for `(local, remote)` NAT types.
#[must_use]
pub fn select_punch_method(local: NatType, remote: NatType) -> PunchMethod {
  UdpNatClass::from(local).select_punch_method(UdpNatClass::from(remote))
}
