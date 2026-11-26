use std::{
  net::{IpAddr, Ipv4Addr, Ipv6Addr},
  str::from_utf8,
};

use qio::dns::{AddrList, MAX_PKT_LEN, MAX_PTR_JUMP, QType};

use crate::error::{DohError, Result};

const HEADER_LEN: usize = 12;
const MAX_LABEL_LEN: usize = 63;
const MAX_NAME_LEN: usize = 255;
const QTAIL_LEN: usize = 5;

const FLAG_RD: u16 = 0x0100;
const FLAG_QR: u16 = 0x8000;
const FLAG_TC: u16 = 0x0200;
const RCODE_MASK: u16 = 0x000F;
const RCODE_OK: u8 = 0;
const RCODE_NXDOMAIN: u8 = 3;

const CLASS_IN: u16 = 1;
const TYPE_A: u16 = 1;
const TYPE_TXT: u16 = 16;
const TYPE_AAAA: u16 = 28;
const TYPE_OPT: u16 = 41;

const LABEL_TOP_MASK: u8 = 0xC0;
const LABEL_PLAIN: u8 = 0x00;
const LABEL_PTR: u8 = 0xC0;
const PTR_LOW_MASK: u8 = 0x3F;

/// DNS record type supported by RFC 8484 DoH queries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DohQType {
  A,
  Aaaa,
  Txt,
}

impl DohQType {
  #[must_use]
  #[inline]
  pub const fn code(self) -> u16 {
    match self {
      Self::A => TYPE_A,
      Self::Aaaa => TYPE_AAAA,
      Self::Txt => TYPE_TXT,
    }
  }

  #[must_use]
  #[inline]
  pub const fn to_qtype(self) -> Option<QType> {
    match self {
      Self::A => Some(QType::A),
      Self::Aaaa => Some(QType::Aaaa),
      Self::Txt => None,
    }
  }
}

/// Decoded DNS answer records for `A`, `AAAA`, or `TXT`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DohReply {
  pub truncated: bool,
  pub min_ttl: u32,
  pub addr_li: AddrList,
  pub txt_li: Vec<String>,
}

/// Encodes one RFC 1035 DNS wire query with ID `0` (RFC 8484 Section 4.1).
pub fn encode_dns_query(buf: &mut [u8; MAX_PKT_LEN], host: &str, qtype: DohQType) -> Result<usize> {
  let name = host.trim().strip_suffix('.').unwrap_or(host.trim());
  if name.is_empty() {
    return Err(DohError::InvalidName);
  }
  buf[..HEADER_LEN].fill(0);
  // Transaction ID is 0 per RFC 8484 Section 4.1 for HTTP cache friendliness.
  buf[2..4].copy_from_slice(&FLAG_RD.to_be_bytes());
  buf[4..6].copy_from_slice(&1u16.to_be_bytes());
  let mut pos = HEADER_LEN;
  let mut total_name = 1usize;
  for label in name.split('.') {
    let len = label.len();
    if len == 0 || len > MAX_LABEL_LEN {
      return Err(DohError::InvalidName);
    }
    total_name += 1 + len;
    if total_name > MAX_NAME_LEN || pos + 1 + len + QTAIL_LEN > buf.len() {
      return Err(DohError::InvalidName);
    }
    buf[pos] = len as u8;
    pos += 1;
    buf[pos..pos + len].copy_from_slice(label.as_bytes());
    pos += len;
  }
  buf[pos] = 0;
  pos += 1;
  buf[pos..pos + 2].copy_from_slice(&qtype.code().to_be_bytes());
  pos += 2;
  buf[pos..pos + 2].copy_from_slice(&CLASS_IN.to_be_bytes());
  pos += 2;
  Ok(pos)
}

/// Decodes one RFC 1035 DNS wire response for `expected` record type.
pub fn decode_dns_reply(pkt: &[u8], expected: DohQType) -> Result<DohReply> {
  if pkt.len() < HEADER_LEN {
    return Err(DohError::MalformedWire);
  }
  let flag = u16::from_be_bytes([pkt[2], pkt[3]]);
  if (flag & FLAG_QR) == 0 {
    return Err(DohError::MalformedWire);
  }
  let rcode = (flag & RCODE_MASK) as u8;
  match rcode {
    RCODE_OK => {}
    RCODE_NXDOMAIN => return Err(DohError::NxDomain),
    other => return Err(DohError::ServerFail(other)),
  }
  if (flag & FLAG_TC) != 0 {
    return Ok(DohReply {
      truncated: true,
      min_ttl: 0,
      addr_li: AddrList::new(),
      txt_li: Vec::new(),
    });
  }

  let q_cnt = u16::from_be_bytes([pkt[4], pkt[5]]);
  let a_cnt = u16::from_be_bytes([pkt[6], pkt[7]]);
  let mut pos = HEADER_LEN;
  for _ in 0..q_cnt {
    pos = skip_name(pkt, pos)?;
    let qt = take_u16(pkt, &mut pos)?;
    let _qclass = take_u16(pkt, &mut pos)?;
    if qt != expected.code() {
      return Err(DohError::MalformedWire);
    }
  }

  let mut addr_li = AddrList::new();
  let mut txt_li = Vec::new();
  let mut min_ttl = u32::MAX;
  let mut answer_seen = false;

  for _ in 0..a_cnt {
    pos = skip_name(pkt, pos)?;
    let rtype = take_u16(pkt, &mut pos)?;
    let rclass = take_u16(pkt, &mut pos)?;
    let ttl = take_u32(pkt, &mut pos)?;
    let rd_len = usize::from(take_u16(pkt, &mut pos)?);
    let Some(end) = pos.checked_add(rd_len) else {
      return Err(DohError::MalformedWire);
    };
    if end > pkt.len() {
      return Err(DohError::MalformedWire);
    }
    if rtype != TYPE_OPT {
      answer_seen = true;
      min_ttl = min_ttl.min(ttl);
    }
    if rclass == CLASS_IN && rtype == expected.code() {
      match (expected, rd_len) {
        (DohQType::A, 4) => {
          let addr = IpAddr::V4(Ipv4Addr::new(
            pkt[pos],
            pkt[pos + 1],
            pkt[pos + 2],
            pkt[pos + 3],
          ));
          if !addr_li.contains(&addr) {
            addr_li.push(addr);
          }
        }
        (DohQType::Aaaa, 16) => {
          let mut raw = [0u8; 16];
          raw.copy_from_slice(&pkt[pos..end]);
          let addr = IpAddr::V6(Ipv6Addr::from(raw));
          if !addr_li.contains(&addr) {
            addr_li.push(addr);
          }
        }
        (DohQType::Txt, _) => {
          decode_txt_rdata(&pkt[pos..end], &mut txt_li)?;
        }
        (DohQType::A | DohQType::Aaaa, _) => return Err(DohError::MalformedWire),
      }
    }
    pos = end;
  }

  Ok(DohReply {
    truncated: false,
    min_ttl: if answer_seen { min_ttl } else { 0 },
    addr_li,
    txt_li,
  })
}

fn decode_txt_rdata(rdata: &[u8], out_li: &mut Vec<String>) -> Result<()> {
  if !rdata.is_empty() {
    let first_len = usize::from(rdata[0]);
    if 1 + first_len == rdata.len() {
      if let Ok(text) = from_utf8(&rdata[1..])
        && !text.is_empty()
      {
        out_li.push(text.to_owned());
      }
      return Ok(());
    }
  }
  let mut off = 0usize;
  let mut combined = Vec::new();
  while off < rdata.len() {
    let seg_len = usize::from(rdata[off]);
    off += 1;
    let Some(next) = off.checked_add(seg_len) else {
      return Err(DohError::MalformedWire);
    };
    if next > rdata.len() {
      return Err(DohError::MalformedWire);
    }
    combined.extend_from_slice(&rdata[off..next]);
    off = next;
  }
  if let Ok(text) = from_utf8(&combined)
    && !text.is_empty()
  {
    out_li.push(text.to_owned());
  }
  Ok(())
}

fn take_u16(pkt: &[u8], pos: &mut usize) -> Result<u16> {
  let Some(end) = pos.checked_add(2) else {
    return Err(DohError::MalformedWire);
  };
  if end > pkt.len() {
    return Err(DohError::MalformedWire);
  }
  let val = u16::from_be_bytes([pkt[*pos], pkt[*pos + 1]]);
  *pos = end;
  Ok(val)
}

fn take_u32(pkt: &[u8], pos: &mut usize) -> Result<u32> {
  let Some(end) = pos.checked_add(4) else {
    return Err(DohError::MalformedWire);
  };
  if end > pkt.len() {
    return Err(DohError::MalformedWire);
  }
  let val = u32::from_be_bytes([pkt[*pos], pkt[*pos + 1], pkt[*pos + 2], pkt[*pos + 3]]);
  *pos = end;
  Ok(val)
}

fn skip_name(pkt: &[u8], start: usize) -> Result<usize> {
  let mut pos = start;
  let mut after = None;
  let mut name_len = 1usize;
  let mut jump_cnt = 0u16;
  loop {
    if pos >= pkt.len() {
      return Err(DohError::MalformedWire);
    }
    let octet = pkt[pos];
    match octet & LABEL_TOP_MASK {
      LABEL_PLAIN => {
        let len = usize::from(octet);
        if len == 0 {
          return Ok(after.unwrap_or(pos + 1));
        }
        let next = pos + 1 + len;
        if next > pkt.len() {
          return Err(DohError::MalformedWire);
        }
        name_len += 1 + len;
        if name_len > MAX_NAME_LEN {
          return Err(DohError::MalformedWire);
        }
        pos = next;
      }
      LABEL_PTR => {
        if pos + 2 > pkt.len() {
          return Err(DohError::MalformedWire);
        }
        let target = (usize::from(octet & PTR_LOW_MASK) << 8) | usize::from(pkt[pos + 1]);
        if target >= pkt.len() {
          return Err(DohError::MalformedWire);
        }
        if target >= pos {
          return Err(DohError::PointerLoop);
        }
        jump_cnt += 1;
        if jump_cnt > MAX_PTR_JUMP {
          return Err(DohError::PointerLoop);
        }
        if after.is_none() {
          after = Some(pos + 2);
        }
        pos = target;
      }
      _ => return Err(DohError::MalformedWire),
    }
  }
}
