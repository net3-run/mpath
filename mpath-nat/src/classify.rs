use std::{iter, net::SocketAddr};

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
/// Maximum distinct ports that can fit within `EASY_PORT_SPAN_MAX` on the ring.
const EASY_PORT_CAP: usize = (EASY_PORT_SPAN_MAX as usize) + 1;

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
      && local.port() == mapped.port()
    {
      let nat = if input.recv_change_ip_port {
        NatType::OpenInternet
      } else {
        NatType::SymUdpFirewall
      };
      return NatReport {
        nat,
        mapped: Some(mapped),
        stride: 0,
      };
    }

    // 1:1 NAT preserves the local port while keeping a single rewritten external IP;
    // changing public IP across endpoints is symmetric NAT rather than no-PAT.
    if let Some(local) = input.local_addr
      && local.ip() != mapped.ip()
      && iter_obs(input, mapped).all(|addr| addr.ip() == mapped.ip() && addr.port() == local.port())
    {
      return NatReport {
        nat: NatType::NoPat,
        mapped: Some(mapped),
        stride: 0,
      };
    }

    // Mapping differs across remote destination endpoints => Symmetric variants.
    if iter_obs(input, mapped).any(|addr| addr != mapped) {
      return Self::classify_symmetric(mapped, input);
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

  fn classify_symmetric(mapped: SocketAddr, input: &NatProbeInput) -> NatReport {
    // Distinct public IPs across STUN endpoints mean the allocation is not a
    // predictable single-IP local stride.
    let same_ip = iter_obs(input, mapped).all(|addr| addr.ip() == mapped.ip());

    // Prefer the dedicated sequential-bind probe; fall back to the multi-STUN
    // query order so classification works without RFC 5780 `OTHER-ADDRESS`.
    let stride = if !same_ip {
      None
    } else if input.port_sample_li.len() >= 2 {
      // The sequential-bind probe is authoritative and tolerates CGNAT strides
      // well above the multi-STUN span gate (e.g. +16..+100).
      infer_stride(&input.port_sample_li)
    } else {
      infer_multi_stun_stride(mapped, input)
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

fn iter_obs(input: &NatProbeInput, mapped: SocketAddr) -> impl Iterator<Item = SocketAddr> + '_ {
  iter::once(mapped)
    .chain(input.mapped_other)
    .chain(input.mapped_stun_li.iter().copied())
}

/// Infers stride from multi-STUN observations on a single external IP without heap allocation.
fn infer_multi_stun_stride(mapped: SocketAddr, input: &NatProbeInput) -> Option<i16> {
  // Any arc covering more than `EASY_PORT_CAP` distinct ports has span > `EASY_PORT_SPAN_MAX`.
  let mut order_li = [0u16; EASY_PORT_CAP];
  let mut cnt = 0usize;
  for addr in iter_obs(input, mapped) {
    let port = addr.port();
    let seen = order_li.get(..cnt)?;
    if seen.contains(&port) {
      continue;
    }
    let slot = order_li.get_mut(cnt)?;
    *slot = port;
    cnt += 1;
  }
  let port_li = order_li.get(..cnt)?;
  if port_cyclic_span(port_li) <= EASY_PORT_SPAN_MAX {
    infer_stride(port_li)
  } else {
    None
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

/// Shortest ring arc covering every distinct port in `port_li` (`len <= EASY_PORT_CAP`).
fn port_cyclic_span(port_li: &[u16]) -> i32 {
  if port_li.len() < 2 {
    return 0;
  }
  let mut idx_li = [0i32; EASY_PORT_CAP];
  let mut cnt = 0usize;
  for (&port, slot) in port_li.iter().zip(idx_li.iter_mut()) {
    *slot = port_index(port);
    cnt += 1;
  }
  let Some(filled) = idx_li.get_mut(..cnt) else {
    return PORT_RING_LEN;
  };
  filled.sort_unstable();
  let mut max_gap = 0;
  let mut prev = filled[0];
  let mut distinct_cnt = 1usize;
  for &cur in filled.iter().skip(1) {
    if cur != prev {
      max_gap = max_gap.max(cur - prev);
      prev = cur;
      distinct_cnt += 1;
    }
  }
  if distinct_cnt < 2 {
    return 0;
  }
  let wrap_gap = filled[0] + PORT_RING_LEN - prev;
  max_gap = max_gap.max(wrap_gap);
  PORT_RING_LEN - max_gap
}

/// Returns a non-zero signed step when consecutive mapped ports follow a
/// consistent small monotonic stride. Wraps across the port ring are normalised,
/// and noisy concurrent-allocation outliers are ignored via median clustering.
fn infer_stride(sample_li: &[u16]) -> Option<i16> {
  if sample_li.len() < 2 {
    return None;
  }
  const MAX_SAMPLE_STEP: usize = 64;
  let mut pos_li = [0i32; MAX_SAMPLE_STEP];
  let mut neg_li = [0i32; MAX_SAMPLE_STEP];
  let mut pos_cnt = 0usize;
  let mut neg_cnt = 0usize;
  let mut non_zero_cnt = 0usize;
  for pair in sample_li.windows(2).take(MAX_SAMPLE_STEP) {
    let [prev, next] = *pair else {
      continue;
    };
    let step = port_step(prev, next);
    if step == 0 {
      continue;
    }
    non_zero_cnt += 1;
    let abs = step.abs();
    if abs > EASY_STRIDE_MAX {
      // Wrap remnants and allocator collisions are not stride evidence.
      continue;
    }
    if step > 0 {
      if let Some(slot) = pos_li.get_mut(pos_cnt) {
        *slot = abs;
        pos_cnt += 1;
      }
    } else if let Some(slot) = neg_li.get_mut(neg_cnt) {
      *slot = abs;
      neg_cnt += 1;
    }
  }
  if non_zero_cnt == 0 {
    return None;
  }

  let (maj_li, maj_cnt, min_cnt, sign) = if pos_cnt >= neg_cnt {
    (pos_li.get_mut(..pos_cnt)?, pos_cnt, neg_cnt, 1)
  } else {
    (neg_li.get_mut(..neg_cnt)?, neg_cnt, pos_cnt, -1)
  };
  if maj_cnt == 0 || maj_cnt <= min_cnt {
    return None;
  }
  maj_li.sort_unstable();
  let median = *maj_li.get(maj_cnt / 2)?;
  let lo = median / 2;
  let hi = median.saturating_mul(2).saturating_add(1);
  let mut inlier_sum = 0i32;
  let mut inlier_cnt = 0usize;
  for &step in maj_li.iter() {
    if step >= lo && step <= hi {
      inlier_sum += step;
      inlier_cnt += 1;
    }
  }
  if inlier_cnt == 0
    || inlier_cnt * 2 <= maj_cnt
    || inlier_cnt * 2 < non_zero_cnt
    || (non_zero_cnt > 1 && inlier_cnt < 2)
  {
    return None;
  }
  let avg = inlier_sum / i32::try_from(inlier_cnt).ok()?;
  i16::try_from(avg * sign).ok()
}
