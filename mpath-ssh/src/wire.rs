use std::str;

use crate::{Error, Result};

const MAX_STRING_LEN: usize = 4 * 1024 * 1024;

/// Growable RFC 4251 binary SSH wire buffer.
#[derive(Clone, Debug, Default)]
pub(crate) struct SshBuf {
  buf: Vec<u8>,
}

impl SshBuf {
  #[must_use]
  pub(crate) fn new() -> Self {
    Self { buf: Vec::new() }
  }

  #[must_use]
  pub(crate) fn with_msg(msg_type: u8) -> Self {
    let mut buf = Vec::with_capacity(64);
    buf.push(msg_type);
    Self { buf }
  }

  pub(crate) fn u8(&mut self, val: u8) {
    self.buf.push(val);
  }

  pub(crate) fn bool(&mut self, val: bool) {
    self.buf.push(u8::from(val));
  }

  pub(crate) fn u32(&mut self, val: u32) {
    self.buf.extend_from_slice(&val.to_be_bytes());
  }

  pub(crate) fn bytes(&mut self, val: &[u8]) {
    let len = u32::try_from(val.len()).unwrap_or(u32::MAX);
    self.u32(len);
    self.buf.extend_from_slice(&val[..len as usize]);
  }

  pub(crate) fn str(&mut self, val: &str) {
    self.bytes(val.as_bytes());
  }

  pub(crate) fn name_list(&mut self, item_li: &[&str]) {
    let joined = item_li.join(",");
    self.str(&joined);
  }

  /// Encodes an unsigned big-endian integer as an RFC 4251 `mpint`.
  pub(crate) fn mpint_unsigned(&mut self, raw: &[u8]) {
    let trimmed = match raw.iter().position(|&b| b != 0) {
      Some(idx) => &raw[idx..],
      None => &[],
    };
    if trimmed.is_empty() {
      self.u32(0);
      return;
    }
    if trimmed[0] & 0x80 != 0 {
      let len = u32::try_from(trimmed.len() + 1).unwrap_or(u32::MAX);
      self.u32(len);
      self.buf.push(0);
      self.buf.extend_from_slice(trimmed);
    } else {
      self.bytes(trimmed);
    }
  }

  pub(crate) fn raw(&mut self, data: &[u8]) {
    self.buf.extend_from_slice(data);
  }

  #[must_use]
  pub(crate) fn as_slice(&self) -> &[u8] {
    &self.buf
  }

  #[must_use]
  pub(crate) fn into_vec(self) -> Vec<u8> {
    self.buf
  }
}

/// Zero-copy cursor reading RFC 4251 primitives from an SSH packet slice.
pub(crate) struct SshReader<'a> {
  src: &'a [u8],
}

impl<'a> SshReader<'a> {
  #[must_use]
  pub(crate) const fn new(src: &'a [u8]) -> Self {
    Self { src }
  }

  #[must_use]
  pub(crate) const fn remaining(&self) -> usize {
    self.src.len()
  }

  pub(crate) fn take(&mut self, len: usize) -> Result<&'a [u8]> {
    if self.src.len() < len {
      return Err(Error::Protocol("truncated ssh packet".into()));
    }
    let (head, tail) = self.src.split_at(len);
    self.src = tail;
    Ok(head)
  }

  pub(crate) fn u8(&mut self) -> Result<u8> {
    Ok(self.take(1)?[0])
  }

  pub(crate) fn bool(&mut self) -> Result<bool> {
    Ok(self.u8()? != 0)
  }

  pub(crate) fn u32(&mut self) -> Result<u32> {
    let raw = self.take(4)?;
    Ok(u32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]))
  }

  pub(crate) fn bytes(&mut self) -> Result<&'a [u8]> {
    let len = usize::try_from(self.u32()?)
      .map_err(|_| Error::Protocol("ssh field length overflow".into()))?;
    if len > MAX_STRING_LEN {
      return Err(Error::Protocol("ssh field length exceeds cap".into()));
    }
    self.take(len)
  }

  pub(crate) fn str(&mut self) -> Result<&'a str> {
    let raw = self.bytes()?;
    str::from_utf8(raw).map_err(|_| Error::Protocol("invalid utf-8 ssh string".into()))
  }

  pub(crate) fn name_list(&mut self) -> Result<Vec<&'a str>> {
    let raw = self.str()?;
    if raw.is_empty() {
      Ok(Vec::new())
    } else {
      Ok(raw.split(',').collect())
    }
  }
}
