//! UDS IPC wire schema and codecs shared by daemon and client commands.

use std::net::IpAddr;

use mpath_codec::{
  Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer, decode_vec_bounded,
  encode_slice,
};
use mpath_link::{decode_opt_ip, encode_opt_ip};

const MAX_CMD_ARG_CNT: usize = 256;
const MAX_PROF_BYTE_CNT: usize = 64 * 1024;
/// Caps one `ListSession` reply so the registry cannot overflow the IPC frame.
pub(crate) const MAX_SESSION_CNT: usize = 256;

/// Wire tags for [`SessionMode`]; also used by the status/CLI session listing.
pub(crate) const MODE_TAG_PTY: u8 = 1;
pub(crate) const MODE_TAG_EXEC: u8 = 2;

/// Execution mode requested for one session in the shared per-user daemon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionMode {
  Pty {
    col_cnt: u16,
    row_cnt: u16,
    cmd_li: Vec<String>,
  },
  Exec {
    cmd_li: Vec<String>,
  },
}

impl SessionMode {
  /// Compact wire tag used by the daemon session registry.
  #[must_use]
  pub const fn tag(&self) -> u8 {
    match self {
      Self::Pty { .. } => MODE_TAG_PTY,
      Self::Exec { .. } => MODE_TAG_EXEC,
    }
  }
}

impl Encode for SessionMode {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    match self {
      Self::Pty {
        col_cnt,
        row_cnt,
        cmd_li,
      } => {
        w.u8(MODE_TAG_PTY)?;
        w.u16_be(*col_cnt)?;
        w.u16_be(*row_cnt)?;
        encode_slice(w, cmd_li, MAX_CMD_ARG_CNT)
      }
      Self::Exec { cmd_li } => {
        w.u8(MODE_TAG_EXEC)?;
        encode_slice(w, cmd_li, MAX_CMD_ARG_CNT)
      }
    }
  }
}

impl<'de> Decode<'de> for SessionMode {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    match r.u8()? {
      MODE_TAG_PTY => Ok(Self::Pty {
        col_cnt: r.u16_be()?,
        row_cnt: r.u16_be()?,
        cmd_li: decode_vec_bounded(r, MAX_CMD_ARG_CNT)?,
      }),
      MODE_TAG_EXEC => Ok(Self::Exec {
        cmd_li: decode_vec_bounded(r, MAX_CMD_ARG_CNT)?,
      }),
      _ => Err(CodecError::Enum),
    }
  }
}

/// One row of `bbb --ls`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionInfo {
  pub uuid: [u8; 16],
  /// `1` for a PTY session, `2` for an exec session.
  pub mode_tag: u8,
  /// Unix seconds when the daemon created the session.
  pub created_unix: u64,
}

impl Encode for SessionInfo {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.buf(&self.uuid)?;
    w.u8(self.mode_tag)?;
    w.u64_be(self.created_unix)
  }
}

impl<'de> Decode<'de> for SessionInfo {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self {
      uuid: r.array()?,
      mode_tag: r.u8()?,
      created_unix: r.u64_be()?,
    })
  }
}

/// Request sent by `bbb --serve-session` to the per-user `bbb --daemon` over UDS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IpcReq {
  Ping,
  CreateSession {
    uuid: [u8; 16],
    mode: SessionMode,
    idle_timeout_sec: u64,
    peer_visible_ip: Option<IpAddr>,
    client_prof_byte_li: Vec<u8>,
    /// Set by a roaming client re-bootstrapping an established session.
    rebootstrap: bool,
  },
  TcpPunch {
    uuid: [u8; 16],
    peer_visible_ip: Option<IpAddr>,
    client_cand_byte_li: Vec<u8>,
  },
  /// Lists the live daemon sessions.
  ListSession,
  /// Takes over an existing session and forces one full-screen resync.
  AttachSession {
    uuid: [u8; 16],
    peer_visible_ip: Option<IpAddr>,
    client_prof_byte_li: Vec<u8>,
  },
  /// Terminates one live session without stopping the daemon.
  KillSession {
    uuid: [u8; 16],
  },
}

impl Encode for IpcReq {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    match self {
      Self::Ping => w.u8(1),
      Self::CreateSession {
        uuid,
        mode,
        idle_timeout_sec,
        peer_visible_ip,
        client_prof_byte_li,
        rebootstrap,
      } => {
        w.u8(2)?;
        w.buf(uuid)?;
        mode.encode(w)?;
        w.u64_be(*idle_timeout_sec)?;
        encode_opt_ip(*peer_visible_ip, w)?;
        encode_slice(w, client_prof_byte_li, MAX_PROF_BYTE_CNT)?;
        w.bool(*rebootstrap)
      }
      Self::TcpPunch {
        uuid,
        peer_visible_ip,
        client_cand_byte_li,
      } => {
        w.u8(3)?;
        w.buf(uuid)?;
        encode_opt_ip(*peer_visible_ip, w)?;
        encode_slice(w, client_cand_byte_li, MAX_PROF_BYTE_CNT)
      }
      Self::ListSession => w.u8(4),
      Self::AttachSession {
        uuid,
        peer_visible_ip,
        client_prof_byte_li,
      } => {
        w.u8(5)?;
        w.buf(uuid)?;
        encode_opt_ip(*peer_visible_ip, w)?;
        encode_slice(w, client_prof_byte_li, MAX_PROF_BYTE_CNT)
      }
      Self::KillSession { uuid } => {
        w.u8(6)?;
        w.buf(uuid)
      }
    }
  }
}

impl<'de> Decode<'de> for IpcReq {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    match r.u8()? {
      1 => Ok(Self::Ping),
      2 => {
        let uuid: [u8; 16] = r.array()?;
        let mode = SessionMode::decode(r)?;
        let idle_timeout_sec = r.u64_be()?;
        let peer_visible_ip = decode_opt_ip(r)?;
        let client_prof_byte_li = decode_vec_bounded(r, MAX_PROF_BYTE_CNT)?;
        let rebootstrap = r.bool()?;
        Ok(Self::CreateSession {
          uuid,
          mode,
          idle_timeout_sec,
          peer_visible_ip,
          client_prof_byte_li,
          rebootstrap,
        })
      }
      3 => {
        let uuid: [u8; 16] = r.array()?;
        let peer_visible_ip = decode_opt_ip(r)?;
        let client_cand_byte_li = decode_vec_bounded(r, MAX_PROF_BYTE_CNT)?;
        Ok(Self::TcpPunch {
          uuid,
          peer_visible_ip,
          client_cand_byte_li,
        })
      }
      4 => Ok(Self::ListSession),
      5 => {
        let uuid: [u8; 16] = r.array()?;
        let peer_visible_ip = decode_opt_ip(r)?;
        let client_prof_byte_li = decode_vec_bounded(r, MAX_PROF_BYTE_CNT)?;
        Ok(Self::AttachSession {
          uuid,
          peer_visible_ip,
          client_prof_byte_li,
        })
      }
      6 => Ok(Self::KillSession { uuid: r.array()? }),
      _ => Err(CodecError::Enum),
    }
  }
}

/// Response returned by `bbb --daemon` to `bbb --serve-session` over UDS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IpcResp {
  Pong {
    pid: u32,
  },
  SessionCreated {
    ok: bool,
    err_msg: String,
    server_prof_byte_li: Vec<u8>,
    tcp_v4_port: u16,
    tcp_v6_port: u16,
    /// True when a re-bootstrap created a fresh session instead of reusing a live one.
    recreated: bool,
  },
  TcpPunchReady {
    ok: bool,
    err_msg: String,
    server_cand_byte_li: Vec<u8>,
  },
  SessionList {
    session_li: Vec<SessionInfo>,
  },
  SessionAttached {
    ok: bool,
    err_msg: String,
    /// Fresh transport key UUID assigned for this attach so handshake and replay state reset cleanly.
    transport_uuid: [u8; 16],
    server_prof_byte_li: Vec<u8>,
    tcp_v4_port: u16,
    tcp_v6_port: u16,
    mode: SessionMode,
  },
  SessionKilled {
    ok: bool,
    err_msg: String,
  },
}

impl Encode for IpcResp {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    match self {
      Self::Pong { pid } => {
        w.u8(1)?;
        w.u32_be(*pid)
      }
      Self::SessionCreated {
        ok,
        err_msg,
        server_prof_byte_li,
        tcp_v4_port,
        tcp_v6_port,
        recreated,
      } => {
        w.u8(2)?;
        w.bool(*ok)?;
        err_msg.encode(w)?;
        encode_slice(w, server_prof_byte_li, MAX_PROF_BYTE_CNT)?;
        w.u16_be(*tcp_v4_port)?;
        w.u16_be(*tcp_v6_port)?;
        w.bool(*recreated)
      }
      Self::TcpPunchReady {
        ok,
        err_msg,
        server_cand_byte_li,
      } => {
        w.u8(3)?;
        w.bool(*ok)?;
        err_msg.encode(w)?;
        encode_slice(w, server_cand_byte_li, MAX_PROF_BYTE_CNT)
      }
      Self::SessionList { session_li } => {
        w.u8(4)?;
        encode_slice(w, session_li, MAX_SESSION_CNT)
      }
      Self::SessionAttached {
        ok,
        err_msg,
        transport_uuid,
        server_prof_byte_li,
        tcp_v4_port,
        tcp_v6_port,
        mode,
      } => {
        w.u8(5)?;
        w.bool(*ok)?;
        err_msg.encode(w)?;
        w.buf(transport_uuid)?;
        encode_slice(w, server_prof_byte_li, MAX_PROF_BYTE_CNT)?;
        w.u16_be(*tcp_v4_port)?;
        w.u16_be(*tcp_v6_port)?;
        mode.encode(w)
      }
      Self::SessionKilled { ok, err_msg } => {
        w.u8(6)?;
        w.bool(*ok)?;
        err_msg.encode(w)
      }
    }
  }
}

impl<'de> Decode<'de> for IpcResp {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    match r.u8()? {
      1 => Ok(Self::Pong { pid: r.u32_be()? }),
      2 => Ok(Self::SessionCreated {
        ok: r.bool()?,
        err_msg: String::decode(r)?,
        server_prof_byte_li: decode_vec_bounded(r, MAX_PROF_BYTE_CNT)?,
        tcp_v4_port: r.u16_be()?,
        tcp_v6_port: r.u16_be()?,
        recreated: r.bool()?,
      }),
      3 => Ok(Self::TcpPunchReady {
        ok: r.bool()?,
        err_msg: String::decode(r)?,
        server_cand_byte_li: decode_vec_bounded(r, MAX_PROF_BYTE_CNT)?,
      }),
      4 => Ok(Self::SessionList {
        session_li: decode_vec_bounded(r, MAX_SESSION_CNT)?,
      }),
      5 => Ok(Self::SessionAttached {
        ok: r.bool()?,
        err_msg: String::decode(r)?,
        transport_uuid: r.array()?,
        server_prof_byte_li: decode_vec_bounded(r, MAX_PROF_BYTE_CNT)?,
        tcp_v4_port: r.u16_be()?,
        tcp_v6_port: r.u16_be()?,
        mode: SessionMode::decode(r)?,
      }),
      6 => Ok(Self::SessionKilled {
        ok: r.bool()?,
        err_msg: String::decode(r)?,
      }),
      _ => Err(CodecError::Enum),
    }
  }
}
