use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use crc32fast::Hasher;
use mpath_codec::{Reader, Writer};

use crate::error::{Error, Result};

const STUN_HDR_LEN: usize = 20;
const STUN_MAGIC: u32 = 0x2112_A442;
const BINDING_REQ: u16 = 0x0001;
const BINDING_RESP: u16 = 0x0101;

const ATTR_MAPPED_ADDR: u16 = 0x0001;
const ATTR_CHANGE_REQ: u16 = 0x0003;
const ATTR_CHANGED_ADDR: u16 = 0x0005;
const ATTR_XOR_MAPPED_ADDR: u16 = 0x0020;
const ATTR_FINGERPRINT: u16 = 0x8028;
const ATTR_OTHER_ADDR: u16 = 0x802C;
const FINGERPRINT_XOR: u32 = 0x5354_554E;

const FAMILY_V4: u8 = 0x01;
const FAMILY_V6: u8 = 0x02;

/// RFC 5389 STUN Binding Request with optional RFC 5780 `CHANGE-REQUEST` and `FINGERPRINT`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StunReq {
  pub tx_id: [u8; 12],
  pub change_ip: bool,
  pub change_port: bool,
  pub add_fingerprint: bool,
}

impl StunReq {
  #[must_use]
  pub const fn new(tx_id: [u8; 12]) -> Self {
    Self {
      tx_id,
      change_ip: false,
      change_port: false,
      add_fingerprint: true,
    }
  }

  /// Encodes the binding request into `buf`, returning the written slice length.
  pub fn encode_to(&self, buf: &mut [u8]) -> Result<usize> {
    let mut w = Writer::new(buf);
    let len_pos = write_header(&mut w, BINDING_REQ, &self.tx_id)?;

    if self.change_ip || self.change_port {
      w.u16_be(ATTR_CHANGE_REQ)?;
      w.u16_be(4)?;
      let flags = (u32::from(self.change_ip) << 2) | (u32::from(self.change_port) << 1);
      w.u32_be(flags)?;
    }

    finish_stun_frame(&mut w, len_pos, self.add_fingerprint)
  }

  /// Decodes a STUN Binding Request, verifying magic cookie and optional FINGERPRINT.
  pub fn decode_from(packet: &[u8]) -> Result<Self> {
    let (msg_type, tx_id, attrs_end, _body_len) = parse_header(packet)?;
    if msg_type != BINDING_REQ {
      return Err(Error::StunMsgType(msg_type));
    }
    let mut change_ip = false;
    let mut change_port = false;
    let mut has_fp = false;

    for_each_attr(packet, attrs_end, |kind, val, attr_start| {
      match kind {
        ATTR_CHANGE_REQ if val.len() == 4 => {
          let flags = u32::from_be_bytes([val[0], val[1], val[2], val[3]]);
          change_ip = (flags & 0x04) != 0;
          change_port = (flags & 0x02) != 0;
        }
        ATTR_FINGERPRINT if val.len() == 4 => {
          verify_fingerprint(&packet[..attr_start], val)?;
          has_fp = true;
        }
        _ => {}
      }
      Ok(())
    })?;

    Ok(Self {
      tx_id,
      change_ip,
      change_port,
      add_fingerprint: has_fp,
    })
  }
}

/// RFC 5389 STUN Binding Response carrying mapped and alternate server endpoints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StunResp {
  pub tx_id: [u8; 12],
  pub mapped: Option<SocketAddr>,
  pub other: Option<SocketAddr>,
  pub add_fingerprint: bool,
}

impl StunResp {
  /// Encodes the binding response into `buf`, returning byte length.
  pub fn encode_to(&self, buf: &mut [u8]) -> Result<usize> {
    let mut w = Writer::new(buf);
    let len_pos = write_header(&mut w, BINDING_RESP, &self.tx_id)?;

    if let Some(sa) = self.mapped {
      encode_attr_addr(&mut w, ATTR_XOR_MAPPED_ADDR, sa, true, &self.tx_id)?;
    }
    if let Some(sa) = self.other {
      encode_attr_addr(&mut w, ATTR_OTHER_ADDR, sa, false, &self.tx_id)?;
    }

    finish_stun_frame(&mut w, len_pos, self.add_fingerprint)
  }

  /// Decodes a STUN Binding Response, verifying magic cookie and FINGERPRINT if present.
  pub fn decode_from(packet: &[u8]) -> Result<Self> {
    let (msg_type, tx_id, attrs_end, _) = parse_header(packet)?;
    if msg_type != BINDING_RESP {
      return Err(Error::StunMsgType(msg_type));
    }
    let mut mapped_plain = None;
    let mut mapped_xor = None;
    let mut other = None;
    let mut add_fingerprint = false;

    for_each_attr(packet, attrs_end, |kind, val, attr_start| {
      match kind {
        ATTR_MAPPED_ADDR => mapped_plain = decode_attr_addr(val, false, &tx_id)?,
        ATTR_XOR_MAPPED_ADDR => mapped_xor = decode_attr_addr(val, true, &tx_id)?,
        ATTR_OTHER_ADDR | ATTR_CHANGED_ADDR => other = decode_attr_addr(val, false, &tx_id)?,
        ATTR_FINGERPRINT if val.len() == 4 => {
          verify_fingerprint(&packet[..attr_start], val)?;
          add_fingerprint = true;
        }
        _ => {}
      }
      Ok(())
    })?;

    Ok(Self {
      tx_id,
      mapped: mapped_xor.or(mapped_plain),
      other,
      add_fingerprint,
    })
  }
}

fn write_header(w: &mut Writer<'_>, msg_type: u16, tx_id: &[u8; 12]) -> Result<usize> {
  w.u16_be(msg_type)?;
  let len_pos = w.position();
  w.u16_be(0)?;
  w.u32_be(STUN_MAGIC)?;
  w.buf(tx_id)?;
  Ok(len_pos)
}

fn for_each_attr(
  packet: &[u8],
  attrs_end: usize,
  mut visit: impl FnMut(u16, &[u8], usize) -> Result<()>,
) -> Result<()> {
  let mut r = Reader::new(&packet[STUN_HDR_LEN..attrs_end]);
  while !r.is_empty() {
    let attr_start = STUN_HDR_LEN + r.position();
    let kind = r.u16_be()?;
    let val_len = usize::from(r.u16_be()?);
    let val = r.take(val_len)?;
    let pad = (4 - (val_len & 3)) & 3;
    if pad > 0 {
      r.skip(pad)?;
    }
    visit(kind, val, attr_start)?;
  }
  Ok(())
}

fn finish_stun_frame(w: &mut Writer<'_>, len_pos: usize, add_fingerprint: bool) -> Result<usize> {
  if add_fingerprint {
    let body_with_fp = w.position() - STUN_HDR_LEN + 8;
    w.fill_u16_be(
      len_pos,
      u16::try_from(body_with_fp).map_err(|_| Error::StunLen)?,
    )?;
    let fp = stun_crc32(&w.as_slice()[..w.position()]) ^ FINGERPRINT_XOR;
    w.u16_be(ATTR_FINGERPRINT)?;
    w.u16_be(4)?;
    w.u32_be(fp)?;
  } else {
    let body_len = w.position() - STUN_HDR_LEN;
    w.fill_u16_be(
      len_pos,
      u16::try_from(body_len).map_err(|_| Error::StunLen)?,
    )?;
  }
  Ok(w.position())
}

fn parse_header(packet: &[u8]) -> Result<(u16, [u8; 12], usize, usize)> {
  if packet.len() < STUN_HDR_LEN {
    return Err(Error::StunLen);
  }
  let mut r = Reader::new(packet);
  let msg_type = r.u16_be()?;
  if (msg_type & 0xC000) != 0 {
    return Err(Error::StunMsgType(msg_type));
  }
  let body_len = usize::from(r.u16_be()?);
  if (body_len & 3) != 0 {
    return Err(Error::StunLen);
  }
  let magic = r.u32_be()?;
  if magic != STUN_MAGIC {
    return Err(Error::StunMagic);
  }
  let tx_id = r.array::<12>()?;
  let attrs_end = STUN_HDR_LEN.checked_add(body_len).ok_or(Error::StunLen)?;
  if packet.len() < attrs_end {
    return Err(Error::StunLen);
  }
  Ok((msg_type, tx_id, attrs_end, body_len))
}

fn stun_crc32(prefix: &[u8]) -> u32 {
  let mut h = Hasher::new();
  h.update(prefix);
  h.finalize()
}

fn verify_fingerprint(prefix: &[u8], raw_fp: &[u8]) -> Result<()> {
  let got = u32::from_be_bytes([raw_fp[0], raw_fp[1], raw_fp[2], raw_fp[3]]);
  let expected = stun_crc32(prefix) ^ FINGERPRINT_XOR;
  if got != expected {
    return Err(Error::StunFingerprint);
  }
  Ok(())
}

fn encode_attr_addr(
  w: &mut Writer<'_>,
  kind: u16,
  sa: SocketAddr,
  xor: bool,
  tx_id: &[u8; 12],
) -> Result<()> {
  let magic_bytes = STUN_MAGIC.to_be_bytes();
  let port = if xor {
    sa.port() ^ u16::from_be_bytes([magic_bytes[0], magic_bytes[1]])
  } else {
    sa.port()
  };
  w.u16_be(kind)?;
  match sa.ip() {
    IpAddr::V4(ip) => {
      w.u16_be(8)?;
      w.u8(0)?;
      w.u8(FAMILY_V4)?;
      w.u16_be(port)?;
      let mut octets = ip.octets();
      if xor {
        for (b, m) in octets.iter_mut().zip(magic_bytes) {
          *b ^= m;
        }
      }
      w.buf(&octets)?;
    }
    IpAddr::V6(ip) => {
      w.u16_be(20)?;
      w.u8(0)?;
      w.u8(FAMILY_V6)?;
      w.u16_be(port)?;
      let mut octets = ip.octets();
      if xor {
        for (i, b) in octets.iter_mut().enumerate() {
          let key = if i < 4 { magic_bytes[i] } else { tx_id[i - 4] };
          *b ^= key;
        }
      }
      w.buf(&octets)?;
    }
  }
  Ok(())
}

fn decode_attr_addr(val: &[u8], xor: bool, tx_id: &[u8; 12]) -> Result<Option<SocketAddr>> {
  if val.len() < 4 {
    return Err(Error::StunLen);
  }
  let magic_bytes = STUN_MAGIC.to_be_bytes();
  let family = val[1];
  let raw_port = u16::from_be_bytes([val[2], val[3]]);
  let port = if xor {
    raw_port ^ u16::from_be_bytes([magic_bytes[0], magic_bytes[1]])
  } else {
    raw_port
  };
  match family {
    FAMILY_V4 if val.len() >= 8 => {
      let mut octets = [val[4], val[5], val[6], val[7]];
      if xor {
        for (b, m) in octets.iter_mut().zip(magic_bytes) {
          *b ^= m;
        }
      }
      Ok(Some(SocketAddr::new(
        IpAddr::V4(Ipv4Addr::from(octets)),
        port,
      )))
    }
    FAMILY_V6 if val.len() >= 20 => {
      let mut octets = [0u8; 16];
      octets.copy_from_slice(&val[4..20]);
      if xor {
        for (i, b) in octets.iter_mut().enumerate() {
          let key = if i < 4 { magic_bytes[i] } else { tx_id[i - 4] };
          *b ^= key;
        }
      }
      Ok(Some(SocketAddr::new(
        IpAddr::V6(Ipv6Addr::from(octets)),
        port,
      )))
    }
    _ => Ok(None),
  }
}
