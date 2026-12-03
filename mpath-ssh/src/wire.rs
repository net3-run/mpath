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
  pub(crate) const fn new() -> Self {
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
    let take = val.len().min(u32::MAX as usize);
    self.u32(take as u32);
    self.buf.extend_from_slice(&val[..take]);
  }

  pub(crate) fn str(&mut self, val: &str) {
    self.bytes(val.as_bytes());
  }

  pub(crate) fn name_list(&mut self, item_li: &[&str]) {
    let total_len = item_li
      .iter()
      .map(|s| s.len())
      .sum::<usize>()
      .saturating_add(item_li.len().saturating_sub(1));
    let take = total_len.min(u32::MAX as usize);
    self.u32(take as u32);
    self.buf.reserve(take);
    let mut rem = take;
    for (idx, item) in item_li.iter().enumerate() {
      if rem == 0 {
        break;
      }
      if idx > 0 {
        self.buf.push(b',');
        rem -= 1;
      }
      let n = item.len().min(rem);
      self.buf.extend_from_slice(&item.as_bytes()[..n]);
      rem -= n;
    }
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
      let len = u32::try_from(trimmed.len().saturating_add(1)).unwrap_or(u32::MAX);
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
    let (head, tail) = self
      .src
      .split_first()
      .ok_or_else(|| Error::Protocol("truncated ssh packet".into()))?;
    self.src = tail;
    Ok(*head)
  }

  pub(crate) fn bool(&mut self) -> Result<bool> {
    Ok(self.u8()? != 0)
  }

  pub(crate) fn u32(&mut self) -> Result<u32> {
    let (head, tail) = self
      .src
      .split_first_chunk::<4>()
      .ok_or_else(|| Error::Protocol("truncated ssh packet".into()))?;
    self.src = tail;
    Ok(u32::from_be_bytes(*head))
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

  pub(crate) fn skip_str(&mut self) -> Result<()> {
    let _ = self.bytes()?;
    Ok(())
  }
}
