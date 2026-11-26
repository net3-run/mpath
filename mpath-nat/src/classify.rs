use std::net::SocketAddr;

use crate::nat_type::NatType;

/// Lowest external port in the contiguous NAT allocation ring; allocators that
/// exhaust `65535` continue at `1024` instead of privileged ports.
const PORT_RING_LOW: i32 = 1024;
/// Length of the usable NAT external-port ring (`1024..=65535`).
const PORT_RING_LEN: i32 = 65536 - PORT_RING_LOW;
/// Largest per-probe port step still treated as a predictable `EasySym` stride.
const EASY_STRIDE_MAX: i32 = 100;
/// Largest spread across distinct multi-STUN mappings still treated as easy-sym.
const EASY_PORT_SPAN_MAX: i32 = 15;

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
  /// Additional external mappings observed from the same local socket against
  /// independent STUN endpoints, in query order. These enable symmetric-NAT
  /// classification without RFC 5780 `OTHER-ADDRESS` support.
  pub mapped_stun_li: Vec<SocketAddr>,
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

/// Sans-I/O RFC 5780 + sequential/multi-STUN stride NAT classifier.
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

    // Every mapping observed for this local socket, in query order.
    let mut obs_li = Vec::with_capacity(2 + input.mapped_stun_li.len());
    obs_li.push(mapped);
    if let Some(other) = input.mapped_other
      && !obs_li.contains(&other)
    {
      obs_li.push(other);
    }
    for &addr in &input.mapped_stun_li {
      if !obs_li.contains(&addr) {
        obs_li.push(addr);
      }
    }

    // Mapping differs across remote destination endpoints => Symmetric variants.
    if obs_li.iter().any(|&addr| addr != mapped) {
      return Self::classify_symmetric(mapped, &obs_li, &input.port_sample_li);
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

  fn classify_symmetric(mapped: SocketAddr, obs_li: &[SocketAddr], sample_li: &[u16]) -> NatReport {
    // Distinct public IPs or a wide port spread across STUN endpoints mean the
    // allocation is not a predictable local stride.
    let same_ip = obs_li.iter().all(|addr| addr.ip() == mapped.ip());
    // Ring span is order-independent, but the stride sign needs query order.
    let order_li: Vec<u16> = obs_li.iter().map(SocketAddr::port).collect();
    let mut sorted_li = order_li.clone();
    sorted_li.sort_unstable();
    sorted_li.dedup();
    let easy = same_ip && port_cyclic_span(&sorted_li) <= EASY_PORT_SPAN_MAX;

    // Prefer the dedicated sequential-bind probe; fall back to the multi-STUN
    // query order so classification works without RFC 5780 `OTHER-ADDRESS`.
    let stride = if !easy {
      None
    } else if sample_li.len() >= 2 {
      // The dedicated sequential-bind probe is authoritative; an inconsistent
      // stride there means the allocator is not predictably easy.
      infer_stride(sample_li)
    } else {
      infer_stride(&order_li)
    };

    if let Some(stride) = stride {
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

/// Position of `port` on the usable external-port ring.
fn port_index(port: u16) -> i32 {
  (i32::from(port) - PORT_RING_LOW).rem_euclid(PORT_RING_LEN)
}

/// Shortest signed step from `prev` to `next` on the external-port ring, so a
/// wrap such as `65535 -> 1024` is reported as `+1` rather than `-64511`.
fn port_step(prev: u16, next: u16) -> i32 {
  let raw = port_index(next) - port_index(prev);
  (raw + PORT_RING_LEN / 2).rem_euclid(PORT_RING_LEN) - PORT_RING_LEN / 2
}

/// Shortest ring arc covering every distinct port in `port_li`.
fn port_cyclic_span(port_li: &[u16]) -> i32 {
  if port_li.len() < 2 {
    return 0;
  }
  let mut idx_li: Vec<i32> = port_li.iter().copied().map(port_index).collect();
  idx_li.sort_unstable();
  idx_li.dedup();
  if idx_li.len() < 2 {
    return 0;
  }
  let mut max_gap = 0;
  for pair in idx_li.windows(2) {
    max_gap = max_gap.max(pair[1] - pair[0]);
  }
  let wrap_gap = idx_li[0] + PORT_RING_LEN - idx_li[idx_li.len() - 1];
  max_gap = max_gap.max(wrap_gap);
  PORT_RING_LEN - max_gap
}

/// Returns a non-zero signed step when consecutive mapped ports follow a
/// consistent small monotonic stride. Wraps across the port ring are normalised,
/// and one noisy sign/magnitude outlier is dropped while a strict majority of
/// the remaining steps must agree.
fn infer_stride(sample_li: &[u16]) -> Option<i16> {
  if sample_li.len() < 2 {
    return None;
  }
  // Slot 0 accumulates decrements, slot 1 increments.
  let mut sum_of = [0i32; 2];
  let mut cnt_of = [0i32; 2];
  let mut min_of = [i32::MAX; 2];
  let mut max_of = [0i32; 2];
  for pair in sample_li.windows(2) {
    let step = port_step(pair[0], pair[1]);
    if step == 0 {
      continue;
    }
    let abs = step.abs();
    if abs > EASY_STRIDE_MAX {
      // Wrap remnants and allocator collisions are not stride evidence.
      continue;
    }
    let slot = usize::from(step > 0);
    sum_of[slot] += abs;
    cnt_of[slot] += 1;
    min_of[slot] = min_of[slot].min(abs);
    max_of[slot] = max_of[slot].max(abs);
  }

  let slot = usize::from(cnt_of[1] >= cnt_of[0]);
  let other = 1 - slot;
  if cnt_of[slot] == 0 || cnt_of[slot] <= cnt_of[other] {
    return None;
  }
  if max_of[slot] > min_of[slot] * 2 + 1 {
    return None;
  }
  let avg = sum_of[slot] / cnt_of[slot];
  let sign = if slot == 1 { 1 } else { -1 };
  i16::try_from(avg * sign).ok()
}
