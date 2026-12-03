use std::net::IpAddr;

use bytes::{BufMut, Bytes, BytesMut};
use mpath_codec::{
  Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer, decode_exact,
  decode_vec_bounded, encode_slice, encode_to_vec,
};

use crate::{
  Error,
  ipc::{SessionMode, decode_opt_ip, encode_opt_ip},
};

/// `MPCTL1` bootstrap wire version carried as a varint prefix on every payload.
///
/// Bump whenever [`BbbSetupReq`], [`BbbSetupAck`], the punch payload layout, or the SSP host-frame
/// compression tag changes so that a stale client or remote binary reports a version skew instead
/// of a bare decode error. Version 5 added the per-session zstd dictionary frame tags.
pub const PROTO_VER: u64 = 5;

/// Encodes `val` behind the [`PROTO_VER`] varint used by the `MPCTL1` bootstrap.
pub fn encode_vered<T: Encode>(val: &T) -> CodecResult<Vec<u8>> {
  let body = encode_to_vec(val, 256)?;
  let mut hdr = [0u8; 10];
  let mut w = Writer::new(&mut hdr);
  w.varint(PROTO_VER)?;
  let hdr_len = w.position();
  let mut out = Vec::with_capacity(hdr_len + body.len());
  out.extend_from_slice(&hdr[..hdr_len]);
  out.extend_from_slice(&body);
  Ok(out)
}

/// Decodes a [`PROTO_VER`]-prefixed payload, rejecting both version skew and trailing bytes.
pub fn decode_vered<'de, T: Decode<'de>>(payload: &'de [u8]) -> crate::Result<T> {
  let mut r = Reader::new(payload);
  let peer_ver = r.varint()?;
  if peer_ver != PROTO_VER {
    return Err(Error::ProtoMismatch {
      peer_ver,
      local_ver: PROTO_VER,
    });
  }
  let rest = r.take_rest();
  Ok(decode_exact(rest)?)
}

/// `MPCTL1` message id carrying initial `bbb` session setup request.
pub const MSG_BBB_SETUP: u16 = 0x8200;
/// `MPCTL1` message id returning daemon UDP/TCP candidates to the client.
pub const MSG_BBB_SETUP_ACK: u16 = 0x8201;
/// `MPCTL1` message id requesting synchronized TCP simultaneous open over SSH.
pub const MSG_BBB_TCP_PUNCH: u16 = 0x8202;
/// `MPCTL1` message id returning daemon TCP simultaneous-open candidates.
pub const MSG_BBB_TCP_PUNCH_ACK: u16 = 0x8203;

const MAX_PROF_BYTE_CNT: usize = 64 * 1024;
const MAX_EXEC_FRAME_LEN: usize = 16 * 1024 * 1024;

/// Client-to-server SSH bootstrap request sent over `MPCTL1`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BbbSetupReq {
  pub uuid: [u8; 16],
  pub mode: SessionMode,
  pub idle_timeout_sec: u64,
  pub port_cnt: u16,
  pub tcp_only: bool,
  pub peer_visible_ip: Option<IpAddr>,
  pub client_prof_byte_li: Vec<u8>,
  /// Set when an established session re-bootstraps after losing every path, so the daemon can
  /// tell "reuse my session" apart from "first connect".
  pub rebootstrap: bool,
}

impl Encode for BbbSetupReq {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.buf(&self.uuid)?;
    self.mode.encode(w)?;
    w.u64_be(self.idle_timeout_sec)?;
    w.u16_be(self.port_cnt)?;
    w.bool(self.tcp_only)?;
    encode_opt_ip(self.peer_visible_ip, w)?;
    encode_slice(w, &self.client_prof_byte_li, MAX_PROF_BYTE_CNT)?;
    w.bool(self.rebootstrap)
  }
}

impl<'de> Decode<'de> for BbbSetupReq {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self {
      uuid: r.array()?,
      mode: SessionMode::decode(r)?,
      idle_timeout_sec: r.u64_be()?,
      port_cnt: r.u16_be()?,
      tcp_only: r.bool()?,
      peer_visible_ip: decode_opt_ip(r)?,
      client_prof_byte_li: decode_vec_bounded(r, MAX_PROF_BYTE_CNT)?,
      rebootstrap: r.bool()?,
    })
  }
}

/// Server-to-client acknowledgement carrying daemon NAT profile and shared IPv4/IPv6 TCP ports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BbbSetupAck {
  pub ok: bool,
  pub err_msg: String,
  pub server_prof_byte_li: Vec<u8>,
  pub tcp_v4_port: u16,
  pub tcp_v6_port: u16,
  /// True when a re-bootstrap had to create a new server session: the peer's existing paths
  /// belong to a dead conversation and can never carry traffic again.
  pub recreated: bool,
}

impl Encode for BbbSetupAck {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.bool(self.ok)?;
    self.err_msg.encode(w)?;
    encode_slice(w, &self.server_prof_byte_li, MAX_PROF_BYTE_CNT)?;
    w.u16_be(self.tcp_v4_port)?;
    w.u16_be(self.tcp_v6_port)?;
    w.bool(self.recreated)
  }
}

impl<'de> Decode<'de> for BbbSetupAck {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self {
      ok: r.bool()?,
      err_msg: String::decode(r)?,
      server_prof_byte_li: decode_vec_bounded(r, MAX_PROF_BYTE_CNT)?,
      tcp_v4_port: r.u16_be()?,
      tcp_v6_port: r.u16_be()?,
      recreated: r.bool()?,
    })
  }
}

/// Client-to-server request initiating synchronized TCP simultaneous open over `MPCTL1`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BbbTcpPunchReq {
  pub uuid: [u8; 16],
  pub peer_visible_ip: Option<IpAddr>,
  pub cand_byte_li: Vec<u8>,
}

impl Encode for BbbTcpPunchReq {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.buf(&self.uuid)?;
    encode_opt_ip(self.peer_visible_ip, w)?;
    encode_slice(w, &self.cand_byte_li, MAX_PROF_BYTE_CNT)
  }
}

impl<'de> Decode<'de> for BbbTcpPunchReq {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self {
      uuid: r.array()?,
      peer_visible_ip: decode_opt_ip(r)?,
      cand_byte_li: decode_vec_bounded(r, MAX_PROF_BYTE_CNT)?,
    })
  }
}

/// Server-to-client reply returning server TCP simultaneous-open candidates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BbbTcpPunchAck {
  pub ok: bool,
  pub err_msg: String,
  pub cand_byte_li: Vec<u8>,
}

impl Encode for BbbTcpPunchAck {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.bool(self.ok)?;
    self.err_msg.encode(w)?;
    encode_slice(w, &self.cand_byte_li, MAX_PROF_BYTE_CNT)
  }
}

impl<'de> Decode<'de> for BbbTcpPunchAck {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self {
      ok: r.bool()?,
      err_msg: String::decode(r)?,
      cand_byte_li: decode_vec_bounded(r, MAX_PROF_BYTE_CNT)?,
    })
  }
}

/// Reliable ordered stream frames used in one-shot `Exec` mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExecStreamFrame {
  Stdin(Bytes),
  StdinEof,
  Stdout(Bytes),
  Stderr(Bytes),
  Exit(i32),
}

impl ExecStreamFrame {
  /// Encodes one `[tag(1B) | len(4B) | payload]` frame into [`Bytes`].
  #[must_use]
  pub fn encode_bytes(&self) -> Bytes {
    let out = match self {
      Self::Stdin(b) | Self::Stdout(b) | Self::Stderr(b) => {
        let tag = match self {
          Self::Stdin(_) => 1u8,
          Self::Stdout(_) => 3u8,
          Self::Stderr(_) => 4u8,
          _ => unreachable!(),
        };
        let mut buf = BytesMut::with_capacity(5 + b.len());
        buf.put_u8(tag);
        buf.put_u32(u32::try_from(b.len()).unwrap_or(u32::MAX));
        buf.extend_from_slice(b);
        buf
      }
      Self::StdinEof => {
        let mut buf = BytesMut::with_capacity(5);
        buf.put_u8(2);
        buf.put_u32(0);
        buf
      }
      Self::Exit(code) => {
        let mut buf = BytesMut::with_capacity(9);
        buf.put_u8(5);
        buf.put_u32(4);
        buf.put_i32(*code);
        buf
      }
    };
    out.freeze()
  }
}

/// Incremental parser reassembling stream chunks into [`ExecStreamFrame`] messages.
#[derive(Default)]
pub struct ExecFrameDecoder {
  buf: Vec<u8>,
  off: usize,
}

impl ExecFrameDecoder {
  /// Appends freshly received ordered stream bytes.
  pub fn push(&mut self, data: &[u8]) {
    if self.off > 0 && self.off >= self.buf.len() {
      self.buf.clear();
      self.off = 0;
    } else if self.off > 8192 {
      let avail = self.buf.len().saturating_sub(self.off);
      self.buf.copy_within(self.off.., 0);
      self.buf.truncate(avail);
      self.off = 0;
    }
    self.buf.extend_from_slice(data);
  }

  /// Pops the next complete frame if available.
  pub fn next_frame(&mut self) -> Result<Option<ExecStreamFrame>, CodecError> {
    let avail = &self.buf[self.off..];
    if avail.len() < 5 {
      return Ok(None);
    }
    let tag = avail[0];
    let len = usize::try_from(u32::from_be_bytes([avail[1], avail[2], avail[3], avail[4]]))
      .map_err(|_| CodecError::BufferFull)?;
    if len > MAX_EXEC_FRAME_LEN {
      return Err(CodecError::BufferFull);
    }
    if avail.len() < 5 + len {
      return Ok(None);
    }
    let payload = &avail[5..5 + len];
    let frame = match tag {
      1 => ExecStreamFrame::Stdin(Bytes::copy_from_slice(payload)),
      2 => ExecStreamFrame::StdinEof,
      3 => ExecStreamFrame::Stdout(Bytes::copy_from_slice(payload)),
      4 => ExecStreamFrame::Stderr(Bytes::copy_from_slice(payload)),
      5 => {
        if payload.len() != 4 {
          return Err(CodecError::Truncated);
        }
        ExecStreamFrame::Exit(i32::from_be_bytes([
          payload[0], payload[1], payload[2], payload[3],
        ]))
      }
      _ => return Err(CodecError::Enum),
    };
    self.off += 5 + len;
    if self.off == self.buf.len() {
      self.buf.clear();
      self.off = 0;
    }
    Ok(Some(frame))
  }
}
