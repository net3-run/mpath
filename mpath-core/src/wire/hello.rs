use mpath_cc::CongestionMode;
use mpath_codec::{Decode, Encode, Reader, Writer};

use crate::error::{Error, Result};

/// Advertises multi-port path expansion support.
pub const CAP_MULTI_PATH: u32 = 1 << 0;
/// Advertises the MTU probe machinery.
pub const CAP_MTU_PROBE: u32 = 1 << 1;
/// Advertises fixed-block systematic GF(256) parity support.
pub const CAP_FEC: u32 = 1 << 2;

/// Largest port list carried by one hello frame.
const PORT_MAX: usize = 16;

fn encode_hello_tail(
  w: &mut Writer<'_>,
  port_li: &[u16],
  caps: u32,
  mtu: u16,
  init_wnd: u32,
  cc_mode: CongestionMode,
) -> Result<()> {
  let cnt = port_li.len().min(PORT_MAX);
  w.u8(cnt as u8)?;
  for port in &port_li[..cnt] {
    w.u16_be(*port)?;
  }
  w.u32_be(caps)?;
  w.u16_be(mtu)?;
  w.u32_be(init_wnd)?;
  cc_mode.encode(w)?;
  Ok(())
}

/// Decoded hello fields after the nonce: `(ports, caps, mtu, init_wnd, cc_mode)`.
type HelloTail = (Vec<u16>, u32, u16, u32, CongestionMode);

fn decode_hello_tail(r: &mut Reader<'_>) -> Result<HelloTail> {
  let cnt = usize::from(r.u8()?);
  if cnt > PORT_MAX {
    return Err(Error::Frame);
  }
  let mut port_li = Vec::with_capacity(cnt);
  for _ in 0..cnt {
    port_li.push(r.u16_be()?);
  }
  Ok((
    port_li,
    r.u32_be()?,
    r.u16_be()?,
    r.u32_be()?,
    CongestionMode::decode(r)?,
  ))
}

/// Handshake request. The client announces its 16-byte session nonce, the
/// local ports a server may dial back for extra paths, capability bits, MTU
/// hint, initial receive window and the initial congestion mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hello {
  pub nonce: [u8; 16],
  pub port_li: Vec<u16>,
  pub caps: u32,
  pub mtu: u16,
  pub init_wnd: u32,
  pub cc_mode: CongestionMode,
}

impl Hello {
  pub fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
    w.buf(&self.nonce)?;
    encode_hello_tail(
      w,
      &self.port_li,
      self.caps,
      self.mtu,
      self.init_wnd,
      self.cc_mode,
    )
  }

  pub fn decode(r: &mut Reader<'_>) -> Result<Self> {
    let nonce = r.array()?;
    let (port_li, caps, mtu, init_wnd, cc_mode) = decode_hello_tail(r)?;
    Ok(Self {
      nonce,
      port_li,
      caps,
      mtu,
      init_wnd,
      cc_mode,
    })
  }
}

/// Handshake response: the server nonce, an echo of the client nonce, the
/// assigned `conv_id` and the same negotiation fields as [`Hello`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HelloAck {
  pub nonce: [u8; 16],
  pub nonce_echo: [u8; 16],
  pub conv_id: u32,
  pub port_li: Vec<u16>,
  pub caps: u32,
  pub mtu: u16,
  pub init_wnd: u32,
  pub cc_mode: CongestionMode,
}

impl HelloAck {
  pub fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
    w.buf(&self.nonce)?;
    w.buf(&self.nonce_echo)?;
    w.u32_be(self.conv_id)?;
    encode_hello_tail(
      w,
      &self.port_li,
      self.caps,
      self.mtu,
      self.init_wnd,
      self.cc_mode,
    )
  }

  pub fn decode(r: &mut Reader<'_>) -> Result<Self> {
    let nonce = r.array()?;
    let nonce_echo = r.array()?;
    let conv_id = r.u32_be()?;
    let (port_li, caps, mtu, init_wnd, cc_mode) = decode_hello_tail(r)?;
    Ok(Self {
      nonce,
      nonce_echo,
      conv_id,
      port_li,
      caps,
      mtu,
      init_wnd,
      cc_mode,
    })
  }
}
