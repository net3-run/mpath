use std::net::SocketAddr;

use crate::nat_type::NatType;

/// Raw STUN probe observations fed into [`NatClassifier::classify`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NatProbeInput {
  /// Bound local socket address used for primary STUN binding.
  pub local_addr: Option<SocketAddr>,
  /// External address reported by the primary STUN endpoint.
  pub mapped_primary: Option<SocketAddr>,
  /// External address observed from the same local socket when querying a second
  /// STUN IP/port (RFC 5780 mapping behavior test).
  pub mapped_other: Option<SocketAddr>,
  /// Received response with `change_ip = true` and `change_port = true`.
  pub recv_change_ip_port: bool,
  /// Received response with `change_ip = false` and `change_port = true`.
  pub recv_change_port: bool,
  /// Mapped ports from sequential local binds against a single STUN endpoint
  /// used to identify predictable monotonic stride on symmetric NATs.
  pub port_sample_li: Vec<u16>,
}

/// NAT classification result with observed external address and port stride.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NatReport {
  pub nat: NatType,
  pub mapped: Option<SocketAddr>,
  pub stride: i16,
}

/// Sans-I/O RFC 5780 + sequential stride NAT classifier.
pub struct NatClassifier;

impl NatClassifier {
  #[must_use]
  pub fn classify(input: &NatProbeInput) -> NatReport {
    let Some(mapped) = input.mapped_primary else {
      return NatReport {
        nat: NatType::Unknown,
        mapped: None,
        stride: 0,
      };
    };

    // Public IP directly bound on the local socket.
    if let Some(local) = input.local_addr
      && local.ip() == mapped.ip()
    {
      let nat = if local.port() == mapped.port() {
        if input.recv_change_ip_port {
          NatType::OpenInternet
        } else {
          NatType::SymUdpFirewall
        }
      } else if input.recv_change_ip_port {
        NatType::NoPat
      } else {
        NatType::FullCone
      };
      return NatReport {
        nat,
        mapped: Some(mapped),
        stride: 0,
      };
    }

    // Mapping differs across remote destination endpoints => Symmetric variants.
    if let Some(other) = input.mapped_other
      && other != mapped
    {
      return Self::classify_symmetric(mapped, &input.port_sample_li);
    }

    // Mapping is endpoint-independent => Cone variants based on filtering test.
    let nat = if input.recv_change_ip_port {
      NatType::FullCone
    } else if input.recv_change_port {
      NatType::Restricted
    } else {
      NatType::PortRestricted
    };
    NatReport {
      nat,
      mapped: Some(mapped),
      stride: 0,
    }
  }

  fn classify_symmetric(mapped: SocketAddr, sample_li: &[u16]) -> NatReport {
    if let Some(stride) = infer_consistent_stride(sample_li) {
      let nat = if stride > 0 {
        NatType::SymmetricEasyInc
      } else {
        NatType::SymmetricEasyDec
      };
      return NatReport {
        nat,
        mapped: Some(mapped),
        stride,
      };
    }
    NatReport {
      nat: NatType::Symmetric,
      mapped: Some(mapped),
      stride: 0,
    }
  }
}

/// Returns a non-zero signed step when consecutive mapped ports follow a
/// consistent small monotonic stride (allowing up to 1 skipped port collision).
fn infer_consistent_stride(sample_li: &[u16]) -> Option<i16> {
  if sample_li.len() < 3 {
    return None;
  }
  let mut sign = 0i32;
  let mut max_abs = 0i32;
  let mut min_abs = i32::MAX;
  for pair in sample_li.windows(2) {
    let diff = i32::from(pair[1]) - i32::from(pair[0]);
    if diff == 0 || diff.abs() > 16 {
      return None;
    }
    let cur_sign = diff.signum();
    if sign == 0 {
      sign = cur_sign;
    } else if sign != cur_sign {
      return None;
    }
    max_abs = max_abs.max(diff.abs());
    min_abs = min_abs.min(diff.abs());
  }
  if max_abs > min_abs * 2 + 1 {
    return None;
  }
  let avg = (min_abs * sign).clamp(i32::from(i16::MIN), i32::from(i16::MAX));
  i16::try_from(avg).ok()
}
