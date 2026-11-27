/// Fixed-size bitmap over the 16-bit UDP/TCP port space.
///
/// Spray candidate lists hold up to ~800 ports that share one peer IP and link
/// kind, so deduplicating on the port alone turns the previous O(K^2)
/// `Vec::contains` scan into O(1) per insert.
pub(crate) struct PortSet {
  bits: [u64; 1024],
}

impl PortSet {
  pub(crate) const fn new() -> Self {
    Self { bits: [0; 1024] }
  }

  /// Records `port` and returns `true` only when it was not present before.
  pub(crate) fn insert(&mut self, port: u16) -> bool {
    let word = usize::from(port) >> 6;
    let bit = 1u64 << (port & 63);
    let fresh = self.bits[word] & bit == 0;
    self.bits[word] |= bit;
    fresh
  }
}

#[cfg(test)]
mod tests {
  use super::PortSet;

  #[test]
  fn insert_reports_only_new_ports() {
    let mut set = PortSet::new();
    assert!(set.insert(0));
    assert!(!set.insert(0));
    assert!(set.insert(1024));
    assert!(set.insert(u16::MAX));
    assert!(!set.insert(u16::MAX));
    assert!(!set.insert(1024));
    assert!(set.insert(65535 - 64));
  }
}
