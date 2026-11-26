use mpath_codec::{Reader, Writer};

use super::error::{Error, Result};

/// Fixed 4-byte relay multiplexer prefix: `channel: u16` + `len: u16`.
pub const CHANNEL_HDR_LEN: usize = 4;

/// Four-byte `ChannelData` frame header prepended to relayed datagrams.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChannelDataHdr {
  pub channel: u16,
  pub len: u16,
}

impl ChannelDataHdr {
  pub fn encode_to(&self, dst: &mut [u8]) -> Result<usize> {
    let mut w = Writer::new(dst);
    w.u16_be(self.channel)?;
    w.u16_be(self.len)?;
    Ok(w.position())
  }

  pub fn decode_from(buf: &[u8]) -> Result<(Self, &[u8])> {
    if buf.len() < CHANNEL_HDR_LEN {
      return Err(Error::Frame);
    }
    let mut r = Reader::new(buf);
    let channel = r.u16_be()?;
    let len = r.u16_be()?;
    let payload_len = usize::from(len);
    if buf.len() < CHANNEL_HDR_LEN + payload_len {
      return Err(Error::Frame);
    }
    Ok((
      Self { channel, len },
      &buf[CHANNEL_HDR_LEN..CHANNEL_HDR_LEN + payload_len],
    ))
  }
}
