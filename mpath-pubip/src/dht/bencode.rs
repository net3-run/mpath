use std::{
  net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6},
  str::from_utf8,
};

use crate::error::{Error, Result};

const MAX_BENCODE_DEPTH: usize = 32;
const BT_PORT_MSG_ID: u8 = 9;
const BT_HANDSHAKE_LEN: usize = 68;
const BT_PROTOCOL_PREFIX: &[u8; 20] = b"\x13BitTorrent protocol";

/// Zero-copy borrowed bencode value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BVal<'a> {
  Bytes(&'a [u8]),
  Int(i64),
  List(Vec<BVal<'a>>),
  Dict(Vec<(&'a [u8], BVal<'a>)>),
}

impl<'a> BVal<'a> {
  #[must_use]
  pub fn dict_get(&self, key: &[u8]) -> Option<&BVal<'a>> {
    let Self::Dict(entry_li) = self else {
      return None;
    };
    entry_li.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
  }

  #[must_use]
  pub fn as_bytes(&self) -> Option<&'a [u8]> {
    match self {
      Self::Bytes(b) => Some(b),
      _ => None,
    }
  }

  #[must_use]
  pub fn as_int(&self) -> Option<i64> {
    match self {
      Self::Int(n) => Some(*n),
      _ => None,
    }
  }
}

/// Decodes one bencode value starting at `raw[0]`, returning `(val, consumed_len)`.
pub fn decode_bencode(raw: &[u8]) -> Result<(BVal<'_>, usize)> {
  decode_at(raw, 0, 0)
}

fn decode_at(raw: &[u8], pos: usize, depth: usize) -> Result<(BVal<'_>, usize)> {
  if depth > MAX_BENCODE_DEPTH || pos >= raw.len() {
    return Err(Error::Bencode);
  }
  match raw[pos] {
    b'i' => {
      let rel = raw[pos + 1..]
        .iter()
        .position(|&b| b == b'e')
        .ok_or(Error::Bencode)?;
      let num_end = pos + 1 + rel;
      let text = from_utf8(&raw[pos + 1..num_end]).map_err(|_| Error::Bencode)?;
      let val = text.parse::<i64>().map_err(|_| Error::Bencode)?;
      Ok((BVal::Int(val), num_end + 1))
    }
    b'l' => {
      let mut cur = pos + 1;
      let mut item_li = Vec::new();
      while cur < raw.len() && raw[cur] != b'e' {
        let (v, next) = decode_at(raw, cur, depth + 1)?;
        item_li.push(v);
        cur = next;
      }
      if cur >= raw.len() {
        return Err(Error::Bencode);
      }
      Ok((BVal::List(item_li), cur + 1))
    }
    b'd' => {
      let mut cur = pos + 1;
      let mut pair_li = Vec::new();
      while cur < raw.len() && raw[cur] != b'e' {
        let (k_val, after_k) = decode_at(raw, cur, depth + 1)?;
        let BVal::Bytes(key) = k_val else {
          return Err(Error::Bencode);
        };
        let (val, next) = decode_at(raw, after_k, depth + 1)?;
        pair_li.push((key, val));
        cur = next;
      }
      if cur >= raw.len() {
        return Err(Error::Bencode);
      }
      Ok((BVal::Dict(pair_li), cur + 1))
    }
    b'0'..=b'9' => {
      let rel = raw[pos..]
        .iter()
        .position(|&b| b == b':')
        .ok_or(Error::Bencode)?;
      let colon = pos + rel;
      let len_str = from_utf8(&raw[pos..colon]).map_err(|_| Error::Bencode)?;
      let byte_len = len_str.parse::<usize>().map_err(|_| Error::Bencode)?;
      let start = colon + 1;
      let end = start.checked_add(byte_len).ok_or(Error::Bencode)?;
      if end > raw.len() {
        return Err(Error::Bencode);
      }
      Ok((BVal::Bytes(&raw[start..end]), end))
    }
    _ => Err(Error::Bencode),
  }
}

/// Parsed response of a BEP 5 / BEP 32 / BEP 42 Mainline DHT `find_node` RPC.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DhtFindNodeResp {
  pub reflected_ip: Option<SocketAddr>,
  pub node4_li: Vec<SocketAddr>,
  pub node6_li: Vec<SocketAddr>,
}

/// Encodes one BEP 32 `find_node` KRPC query with `"want": ["n4", "n6"]` into stack `buf`.
pub fn encode_find_node(
  buf: &mut [u8; 128],
  tx_id: [u8; 2],
  node_id: &[u8; 20],
  target_id: &[u8; 20],
) -> usize {
  let mut p = 0usize;
  let mut put = |slice: &[u8]| {
    buf[p..p + slice.len()].copy_from_slice(slice);
    p += slice.len();
  };
  put(b"d1:ad2:id20:");
  put(node_id);
  put(b"6:target20:");
  put(target_id);
  put(b"4:wantl2:n42:n6ee1:q9:find_node1:t2:");
  put(&tx_id);
  put(b"1:y1:qe");
  p
}

/// Decodes one BEP 32 / BEP 42 DHT `find_node` response packet.
pub fn decode_find_node_resp(pkt: &[u8], expected_tx: [u8; 2]) -> Result<DhtFindNodeResp> {
  let (root, _) = decode_bencode(pkt)?;
  let Some(tx) = root.dict_get(b"t").and_then(BVal::as_bytes) else {
    return Err(Error::DhtProtocol);
  };
  if tx != expected_tx {
    return Err(Error::DhtProtocol);
  }
  if root.dict_get(b"y").and_then(BVal::as_bytes) != Some(b"r") {
    return Err(Error::DhtProtocol);
  }

  let reflected_ip = root
    .dict_get(b"ip")
    .and_then(BVal::as_bytes)
    .and_then(decode_compact_socket_addr);

  let mut node4_li = Vec::new();
  let mut node6_li = Vec::new();
  if let Some(r_dict) = root.dict_get(b"r") {
    if let Some(node4_raw) = r_dict.dict_get(b"nodes").and_then(BVal::as_bytes) {
      for chunk in node4_raw.as_chunks::<26>().0 {
        if let Some(sa) = decode_compact_socket_addr(&chunk[20..26])
          && sa.port() != 0
        {
          node4_li.push(sa);
        }
      }
    }
    if let Some(node6_raw) = r_dict.dict_get(b"nodes6").and_then(BVal::as_bytes) {
      for chunk in node6_raw.as_chunks::<38>().0 {
        if let Some(sa) = decode_compact_socket_addr(&chunk[20..38])
          && sa.port() != 0
        {
          node6_li.push(sa);
        }
      }
    }
  }

  Ok(DhtFindNodeResp {
    reflected_ip,
    node4_li,
    node6_li,
  })
}

/// Decodes a compact 6-byte IPv4 or 18-byte IPv6 `(ip, be_port)` slice.
#[must_use]
pub fn decode_compact_socket_addr(raw: &[u8]) -> Option<SocketAddr> {
  match raw.len() {
    6 => {
      let ip = Ipv4Addr::new(raw[0], raw[1], raw[2], raw[3]);
      let port = u16::from_be_bytes([raw[4], raw[5]]);
      Some(SocketAddr::V4(SocketAddrV4::new(ip, port)))
    }
    18 => {
      let mut oct = [0u8; 16];
      oct.copy_from_slice(&raw[..16]);
      let port = u16::from_be_bytes([raw[16], raw[17]]);
      Some(SocketAddr::V6(SocketAddrV6::new(
        Ipv6Addr::from(oct),
        port,
        0,
        0,
      )))
    }
    _ => None,
  }
}

/// Parsed `.torrent` metadata needed to announce to an HTTP tracker and initiate BT handshakes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TorrentMeta {
  pub info_hash: [u8; 20],
  pub tracker_li: Vec<String>,
}

/// Extracts SHA-1 `info_hash` over the exact raw bencoded `info` dictionary slice
/// together with `announce` / `announce-list` URLs.
pub fn parse_torrent_meta(raw: &[u8]) -> Result<TorrentMeta> {
  let (root, _) = decode_bencode(raw)?;
  if !matches!(root, BVal::Dict(_)) {
    return Err(Error::Bencode);
  }
  let mut tracker_li = Vec::new();
  if let Some(ann) = root.dict_get(b"announce").and_then(BVal::as_bytes)
    && let Ok(u) = from_utf8(ann)
  {
    tracker_li.push(u.to_owned());
  }
  if let Some(BVal::List(tier_li)) = root.dict_get(b"announce-list") {
    for tier in tier_li {
      if let BVal::List(url_li) = tier {
        for item in url_li {
          if let Some(u_bytes) = item.as_bytes()
            && let Ok(u) = from_utf8(u_bytes)
            && !tracker_li.iter().any(|existing| existing == u)
          {
            tracker_li.push(u.to_owned());
          }
        }
      }
    }
  }

  let info_hash = find_info_sha1(raw)?;
  Ok(TorrentMeta {
    info_hash,
    tracker_li,
  })
}

fn find_info_sha1(raw: &[u8]) -> Result<[u8; 20]> {
  if raw.first() != Some(&b'd') {
    return Err(Error::Bencode);
  }
  let mut cur = 1usize;
  while cur < raw.len() && raw[cur] != b'e' {
    let (k_val, after_k) = decode_at(raw, cur, 1)?;
    let BVal::Bytes(key) = k_val else {
      return Err(Error::Bencode);
    };
    let (_, after_v) = decode_at(raw, after_k, 1)?;
    if key == b"info" {
      return Ok(sha1_digest(&raw[after_k..after_v]));
    }
    cur = after_v;
  }
  Err(Error::Bencode)
}

/// Decodes tracker announce peers from compact `peers` / `peers6` and dict-list `peers`.
pub fn decode_tracker_peer_li(raw: &[u8]) -> Result<Vec<SocketAddr>> {
  let (root, _) = decode_bencode(raw)?;
  let mut out = Vec::new();
  if let Some(peer_raw) = root.dict_get(b"peers") {
    match peer_raw {
      BVal::Bytes(compact4) => {
        for chunk in compact4.as_chunks::<6>().0 {
          if let Some(sa) = decode_compact_socket_addr(chunk)
            && sa.port() != 0
          {
            out.push(sa);
          }
        }
      }
      BVal::List(dict_li) => {
        for item in dict_li {
          if let (Some(ip_raw), Some(port_i)) = (
            item.dict_get(b"ip").and_then(BVal::as_bytes),
            item.dict_get(b"port").and_then(BVal::as_int),
          ) && let Ok(ip_str) = from_utf8(ip_raw)
            && let Ok(ip) = ip_str.parse::<IpAddr>()
            && let Ok(port) = u16::try_from(port_i)
            && port != 0
          {
            out.push(SocketAddr::new(ip, port));
          }
        }
      }
      _ => {}
    }
  }
  if let Some(peer6_raw) = root.dict_get(b"peers6").and_then(BVal::as_bytes) {
    for chunk in peer6_raw.as_chunks::<18>().0 {
      if let Some(sa) = decode_compact_socket_addr(chunk)
        && sa.port() != 0
      {
        out.push(sa);
      }
    }
  }
  Ok(out)
}

/// Encodes a 68-byte BitTorrent peer-wire handshake with the BEP 5 DHT support bit (`flags[7] |= 1`).
#[must_use]
pub fn encode_bt_handshake(info_hash: &[u8; 20], peer_id: &[u8; 20]) -> [u8; BT_HANDSHAKE_LEN] {
  let mut out = [0u8; BT_HANDSHAKE_LEN];
  out[..20].copy_from_slice(BT_PROTOCOL_PREFIX);
  // Byte 27 is reserved[7]; bit 0 advertises Mainline DHT PORT message support.
  out[27] = 0x01;
  out[28..48].copy_from_slice(info_hash);
  out[48..68].copy_from_slice(peer_id);
  out
}

/// Parses peer handshake + trailing length-prefixed peer-wire messages for a BT `PORT` (id `9`) hint.
/// Returns `(valid_handshake, remote_dht_bit, port_hint)`.
#[must_use]
pub fn parse_bt_port_from_stream(buf: &[u8]) -> (bool, bool, Option<u16>) {
  if buf.len() < BT_HANDSHAKE_LEN || &buf[..20] != BT_PROTOCOL_PREFIX {
    return (false, false, None);
  }
  let dht_bit = (buf[27] & 0x01) != 0;
  let mut off = BT_HANDSHAKE_LEN;
  while off + 4 <= buf.len() {
    let mlen = u32::from_be_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]) as usize;
    off += 4;
    if mlen == 0 {
      continue;
    }
    if mlen > 65_536 || off + mlen > buf.len() {
      break;
    }
    if buf[off] == BT_PORT_MSG_ID && mlen == 3 {
      let port = u16::from_be_bytes([buf[off + 1], buf[off + 2]]);
      if port != 0 {
        return (true, dht_bit, Some(port));
      }
    }
    off += mlen;
  }
  (true, dht_bit, None)
}

/// RFC 3174 SHA-1 digest used exclusively for BitTorrent v1 `.torrent` `info_hash`.
#[must_use]
pub fn sha1_digest(data: &[u8]) -> [u8; 20] {
  let mut h: [u32; 5] = [
    0x6745_2301,
    0xEFCD_AB89,
    0x98BA_DCFE,
    0x1032_5476,
    0xC3D2_E1F0,
  ];
  let bit_len = (data.len() as u64).wrapping_mul(8);
  let (full_li, rem) = data.as_chunks::<64>();
  for block in full_li {
    sha1_compress(&mut h, block);
  }
  // Tail padding needs at most two 64-byte stack blocks; zero heap allocations.
  let pad_len = if rem.len() < 56 { 64 } else { 128 };
  let mut tail = [0u8; 128];
  tail[..rem.len()].copy_from_slice(rem);
  tail[rem.len()] = 0x80;
  tail[pad_len - 8..pad_len].copy_from_slice(&bit_len.to_be_bytes());
  sha1_compress(&mut h, &tail[..64]);
  if pad_len == 128 {
    sha1_compress(&mut h, &tail[64..128]);
  }

  let mut out = [0u8; 20];
  for (i, word) in h.iter().enumerate() {
    out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
  }
  out
}

fn sha1_compress(h: &mut [u32; 5], block: &[u8]) {
  let mut w = [0u32; 80];
  for (idx, word) in block.as_chunks::<4>().0.iter().enumerate() {
    w[idx] = u32::from_be_bytes(*word);
  }
  for i in 16..80 {
    w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
  }
  let [mut a, mut b, mut c, mut d, mut e] = *h;
  for (i, &wi) in w.iter().enumerate() {
    let (f, k) = match i {
      0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999u32),
      20..=39 => (b ^ c ^ d, 0x6ED9_EBA1u32),
      40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDCu32),
      _ => (b ^ c ^ d, 0xCA62_C1D6u32),
    };
    let tmp = a
      .rotate_left(5)
      .wrapping_add(f)
      .wrapping_add(e)
      .wrapping_add(k)
      .wrapping_add(wi);
    e = d;
    d = c;
    c = b.rotate_left(30);
    b = a;
    a = tmp;
  }
  h[0] = h[0].wrapping_add(a);
  h[1] = h[1].wrapping_add(b);
  h[2] = h[2].wrapping_add(c);
  h[3] = h[3].wrapping_add(d);
  h[4] = h[4].wrapping_add(e);
}
