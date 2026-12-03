use crate::{
  Result,
  wire::{SshBuf, SshReader},
};

/// Minimal RFC 4251 wire encoder shared by mock SSH servers in tests.
#[derive(Clone, Debug, Default)]
pub struct MockSshBuf(SshBuf);

impl MockSshBuf {
  #[must_use]
  pub const fn new() -> Self {
    Self(SshBuf::new())
  }

  #[must_use]
  pub fn with_msg(msg_type: u8) -> Self {
    Self(SshBuf::with_msg(msg_type))
  }

  pub fn bool(&mut self, val: bool) {
    self.0.bool(val);
  }

  pub fn u32(&mut self, val: u32) {
    self.0.u32(val);
  }

  pub fn bytes(&mut self, val: &[u8]) {
    self.0.bytes(val);
  }

  pub fn str(&mut self, val: &str) {
    self.0.str(val);
  }

  /// Encodes an unsigned big-endian integer as an RFC 4251 `mpint`.
  pub fn mpint(&mut self, raw: &[u8]) {
    self.0.mpint_unsigned(raw);
  }

  /// Appends already-encoded bytes without a length prefix.
  pub fn raw(&mut self, data: &[u8]) {
    self.0.raw(data);
  }

  #[must_use]
  pub fn as_slice(&self) -> &[u8] {
    self.0.as_slice()
  }

  #[must_use]
  pub fn into_vec(self) -> Vec<u8> {
    self.0.into_vec()
  }
}

/// Zero-copy RFC 4251 reader shared by mock SSH servers in tests.
pub struct MockSshReader<'a>(SshReader<'a>);

impl<'a> MockSshReader<'a> {
  #[must_use]
  pub const fn new(src: &'a [u8]) -> Self {
    Self(SshReader::new(src))
  }

  #[must_use]
  pub const fn remaining(&self) -> usize {
    self.0.remaining()
  }

  pub fn take(&mut self, len: usize) -> Result<&'a [u8]> {
    self.0.take(len)
  }

  pub fn u8(&mut self) -> Result<u8> {
    self.0.u8()
  }

  pub fn bool(&mut self) -> Result<bool> {
    self.0.bool()
  }

  pub fn u32(&mut self) -> Result<u32> {
    self.0.u32()
  }

  pub fn bytes(&mut self) -> Result<&'a [u8]> {
    self.0.bytes()
  }

  pub fn str(&mut self) -> Result<&'a str> {
    self.0.str()
  }
}
