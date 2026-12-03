use std::time::Duration;

use crate::{
  Error, Result,
  wire::{SshBuf, SshReader},
};

const AGENT_RPC_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_AGENT_RESP_LEN: usize = 1024 * 1024;

const SSH_AGENTC_REQUEST_IDENTITIES: u8 = 11;
const SSH_AGENT_IDENTITIES_ANSWER: u8 = 12;
const SSH_AGENTC_SIGN_REQUEST: u8 = 13;
const SSH_AGENT_SIGN_RESPONSE: u8 = 14;
const SSH_AGENT_RSA_SHA2_256: u32 = 2;
const SSH_AGENT_RSA_SHA2_512: u32 = 4;

fn frame_agent_req(req: &[u8]) -> Result<Vec<u8>> {
  let len =
    u32::try_from(req.len()).map_err(|_| Error::Protocol("agent request too large".into()))?;
  let cap = 4usize
    .checked_add(req.len())
    .ok_or_else(|| Error::Protocol("agent request too large".into()))?;
  let mut framed = Vec::with_capacity(cap);
  framed.extend_from_slice(&len.to_be_bytes());
  framed.extend_from_slice(req);
  Ok(framed)
}

fn parse_agent_resp_len(len_buf: [u8; 4]) -> Result<usize> {
  let resp_len = usize::try_from(u32::from_be_bytes(len_buf))
    .map_err(|_| Error::Protocol("agent response length overflow".into()))?;
  if resp_len == 0 || resp_len > MAX_AGENT_RESP_LEN {
    return Err(Error::Protocol("invalid ssh-agent response length".into()));
  }
  Ok(resp_len)
}

#[derive(Clone, Debug)]
pub(crate) struct AgentIdentity {
  pub(crate) blob: Vec<u8>,
  pub(crate) key_type: String,
}

#[cfg(unix)]
mod imp {
  use std::env;

  use hio::{
    buf::{ReadRentExt, WriteRentExt},
    net::try_current_net_core,
    time::timeout,
    uds::UnixStream,
  };

  use super::{AGENT_RPC_TIMEOUT, frame_agent_req, parse_agent_resp_len};
  use crate::{Error, Result};

  pub(super) async fn agent_rpc(req: &[u8]) -> Result<Vec<u8>> {
    let sock_path = env::var_os("SSH_AUTH_SOCK")
      .ok_or_else(|| Error::Protocol("SSH_AUTH_SOCK not set".into()))?;
    let core = try_current_net_core()
      .ok_or_else(|| Error::Protocol("ssh-agent requires a hio Runtime".into()))?;
    let framed = frame_agent_req(req)?;
    timeout(AGENT_RPC_TIMEOUT, async {
      let mut stream = UnixStream::connect(core, sock_path).await?;
      let (res, _) = stream.write_all(framed).await;
      res?;
      let (res, len_buf) = stream.read_exact(vec![0u8; 4]).await;
      res?;
      let resp_len = parse_agent_resp_len([len_buf[0], len_buf[1], len_buf[2], len_buf[3]])?;
      let (res, body) = stream.read_exact(vec![0u8; resp_len]).await;
      res?;
      Ok(body)
    })
    .await
    .map_err(|_| Error::Timeout)?
  }
}

#[cfg(not(unix))]
mod imp {
  #[cfg(windows)]
  use hio::{spawn_blocking, time::timeout};

  #[cfg(windows)]
  use super::AGENT_RPC_TIMEOUT;
  use crate::{Error, Result};

  #[cfg(windows)]
  mod win_pipe {
    use std::{
      fs::OpenOptions,
      io::{Read, Write},
    };

    use super::super::{frame_agent_req, parse_agent_resp_len};
    use crate::Result;

    const PIPE_PATH: &str = r"\\.\pipe\openssh-ssh-agent";

    pub(super) fn pipe_rpc(req: &[u8]) -> Result<Vec<u8>> {
      let framed = frame_agent_req(req)?;
      let mut pipe = OpenOptions::new().read(true).write(true).open(PIPE_PATH)?;
      pipe.write_all(&framed)?;
      pipe.flush()?;

      let mut len_buf = [0u8; 4];
      pipe.read_exact(&mut len_buf)?;
      let resp_len = parse_agent_resp_len(len_buf)?;
      let mut body = vec![0u8; resp_len];
      pipe.read_exact(&mut body)?;
      Ok(body)
    }
  }

  pub(super) async fn agent_rpc(req: &[u8]) -> Result<Vec<u8>> {
    #[cfg(windows)]
    {
      let owned = req.to_vec();
      timeout(
        AGENT_RPC_TIMEOUT,
        spawn_blocking(move || win_pipe::pipe_rpc(&owned)),
      )
      .await
      .map_err(|_| Error::Timeout)?
      .map_err(Error::Io)?
    }
    #[cfg(not(windows))]
    {
      let _ = req;
      Err(Error::AuthFailed)
    }
  }
}

pub(crate) async fn list_identity() -> Vec<AgentIdentity> {
  let Ok(body) = imp::agent_rpc(&[SSH_AGENTC_REQUEST_IDENTITIES]).await else {
    return Vec::new();
  };
  let mut r = SshReader::new(&body);
  let Ok(SSH_AGENT_IDENTITIES_ANSWER) = r.u8() else {
    return Vec::new();
  };
  let Ok(cnt) = r.u32() else {
    return Vec::new();
  };
  let mut id_li = Vec::with_capacity(usize::try_from(cnt).unwrap_or(0).min(64));
  for _ in 0..cnt.min(64) {
    let Ok(blob) = r.bytes() else {
      break;
    };
    let Ok(_comment) = r.bytes() else {
      break;
    };
    let mut kr = SshReader::new(blob);
    let Ok(key_type) = kr.str() else {
      continue;
    };
    id_li.push(AgentIdentity {
      blob: blob.to_vec(),
      key_type: key_type.to_string(),
    });
  }
  id_li
}

pub(crate) async fn sign_with_agent(
  key_blob: &[u8],
  alg_name: &str,
  data: &[u8],
) -> Result<Vec<u8>> {
  let sig_flag = match alg_name {
    "rsa-sha2-512" => SSH_AGENT_RSA_SHA2_512,
    "rsa-sha2-256" => SSH_AGENT_RSA_SHA2_256,
    _ => 0,
  };
  let mut req = SshBuf::with_msg(SSH_AGENTC_SIGN_REQUEST);
  req.bytes(key_blob);
  req.bytes(data);
  req.u32(sig_flag);
  let body = imp::agent_rpc(req.as_slice()).await?;
  let mut r = SshReader::new(&body);
  if r.u8()? != SSH_AGENT_SIGN_RESPONSE {
    return Err(Error::AuthFailed);
  }
  let sig_blob = r.bytes()?;
  if r.remaining() != 0 {
    return Err(Error::AuthFailed);
  }
  Ok(sig_blob.to_vec())
}
