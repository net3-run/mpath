use std::time::Duration;

use qio::time::timeout;

use crate::Result;

const AGENT_RPC_TIMEOUT: Duration = Duration::from_secs(5);

const SSH_AGENTC_REQUEST_IDENTITIES: u8 = 11;
const SSH_AGENT_IDENTITIES_ANSWER: u8 = 12;
const SSH_AGENTC_SIGN_REQUEST: u8 = 13;
const SSH_AGENT_SIGN_RESPONSE: u8 = 14;
const SSH_AGENT_RSA_SHA2_256: u32 = 2;
const SSH_AGENT_RSA_SHA2_512: u32 = 4;

#[derive(Clone, Debug)]
pub(crate) struct AgentIdentity {
  pub(crate) blob: Vec<u8>,
  pub(crate) key_type: String,
}

#[cfg(unix)]
mod imp {
  use std::env;

  use qio::{
    buf::{ReadRentExt, WriteRentExt},
    net::try_current_net_core,
    uds::UnixStream,
  };

  use super::{
    AGENT_RPC_TIMEOUT, AgentIdentity, SSH_AGENT_IDENTITIES_ANSWER, SSH_AGENT_RSA_SHA2_256,
    SSH_AGENT_RSA_SHA2_512, SSH_AGENT_SIGN_RESPONSE, SSH_AGENTC_REQUEST_IDENTITIES,
    SSH_AGENTC_SIGN_REQUEST, timeout,
  };
  use crate::{
    Error, Result,
    wire::{SshBuf, SshReader},
  };

  async fn agent_rpc(req: &[u8]) -> Result<Vec<u8>> {
    let sock_path = env::var_os("SSH_AUTH_SOCK")
      .ok_or_else(|| Error::Protocol("SSH_AUTH_SOCK not set".into()))?;
    let core = try_current_net_core()
      .ok_or_else(|| Error::Protocol("ssh-agent requires a qio Runtime".into()))?;
    timeout(AGENT_RPC_TIMEOUT, async {
      let mut stream = UnixStream::connect(core, sock_path).await?;
      let len =
        u32::try_from(req.len()).map_err(|_| Error::Protocol("agent request too large".into()))?;
      let mut framed = Vec::with_capacity(4 + req.len());
      framed.extend_from_slice(&len.to_be_bytes());
      framed.extend_from_slice(req);
      let (res, _) = stream.write_all(framed).await;
      res?;
      let (res, len_buf) = stream.read_exact(vec![0u8; 4]).await;
      res?;
      let resp_len = usize::try_from(u32::from_be_bytes([
        len_buf[0], len_buf[1], len_buf[2], len_buf[3],
      ]))
      .map_err(|_| Error::Protocol("agent response length overflow".into()))?;
      if resp_len == 0 || resp_len > 1024 * 1024 {
        return Err(Error::Protocol("invalid ssh-agent response length".into()));
      }
      let (res, body) = stream.read_exact(vec![0u8; resp_len]).await;
      res?;
      Ok(body)
    })
    .await
    .map_err(|_| Error::Timeout)?
  }

  pub(crate) async fn list_identities() -> Vec<AgentIdentity> {
    let req = [SSH_AGENTC_REQUEST_IDENTITIES];
    let Ok(body) = agent_rpc(&req).await else {
      return Vec::new();
    };
    let mut r = SshReader::new(&body);
    let Ok(kind) = r.u8() else {
      return Vec::new();
    };
    if kind != SSH_AGENT_IDENTITIES_ANSWER {
      return Vec::new();
    }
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
    let flags = match alg_name {
      "rsa-sha2-512" => SSH_AGENT_RSA_SHA2_512,
      "rsa-sha2-256" => SSH_AGENT_RSA_SHA2_256,
      _ => 0,
    };
    let mut req = SshBuf::with_msg(SSH_AGENTC_SIGN_REQUEST);
    req.bytes(key_blob);
    req.bytes(data);
    req.u32(flags);
    let body = agent_rpc(req.as_slice()).await?;
    let mut r = SshReader::new(&body);
    let kind = r.u8()?;
    if kind != SSH_AGENT_SIGN_RESPONSE {
      return Err(Error::AuthFailed);
    }
    let sig_blob = r.bytes()?;
    if r.remaining() != 0 {
      return Err(Error::AuthFailed);
    }
    Ok(sig_blob.to_vec())
  }
}

#[cfg(not(unix))]
mod imp {
  #[cfg(windows)]
  use super::AGENT_RPC_TIMEOUT;
  use super::AgentIdentity;
  #[cfg(windows)]
  use qio::{spawn_blocking, time::timeout};
  #[cfg(not(windows))]
  use crate::Error;

  #[cfg(windows)]
  mod win_pipe {
    use std::{
      fs::OpenOptions,
      io::{Read, Write},
    };

    use super::super::{
      AgentIdentity, SSH_AGENT_IDENTITIES_ANSWER, SSH_AGENT_RSA_SHA2_256, SSH_AGENT_RSA_SHA2_512,
      SSH_AGENT_SIGN_RESPONSE, SSH_AGENTC_REQUEST_IDENTITIES, SSH_AGENTC_SIGN_REQUEST,
    };
    use crate::{
      Error, Result,
      wire::{SshBuf, SshReader},
    };

    const PIPE_PATH: &str = r"\\.\pipe\openssh-ssh-agent";

    fn pipe_rpc(req: &[u8]) -> Result<Vec<u8>> {
      let mut pipe = OpenOptions::new().read(true).write(true).open(PIPE_PATH)?;
      let len =
        u32::try_from(req.len()).map_err(|_| Error::Protocol("agent request too large".into()))?;
      let mut framed = Vec::with_capacity(4 + req.len());
      framed.extend_from_slice(&len.to_be_bytes());
      framed.extend_from_slice(req);
      pipe.write_all(&framed)?;
      pipe.flush()?;

      let mut len_buf = [0u8; 4];
      pipe.read_exact(&mut len_buf)?;
      let resp_len = usize::try_from(u32::from_be_bytes(len_buf))
        .map_err(|_| Error::Protocol("agent response length overflow".into()))?;
      if resp_len == 0 || resp_len > 1024 * 1024 {
        return Err(Error::Protocol("invalid ssh-agent response length".into()));
      }
      let mut body = vec![0u8; resp_len];
      pipe.read_exact(&mut body)?;
      Ok(body)
    }

    pub(super) fn list_identities() -> Vec<AgentIdentity> {
      let Ok(body) = pipe_rpc(&[SSH_AGENTC_REQUEST_IDENTITIES]) else {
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

    pub(super) fn sign_with_agent(key_blob: &[u8], alg_name: &str, data: &[u8]) -> Result<Vec<u8>> {
      let flags = match alg_name {
        "rsa-sha2-512" => SSH_AGENT_RSA_SHA2_512,
        "rsa-sha2-256" => SSH_AGENT_RSA_SHA2_256,
        _ => 0,
      };
      let mut req = SshBuf::with_msg(SSH_AGENTC_SIGN_REQUEST);
      req.bytes(key_blob);
      req.bytes(data);
      req.u32(flags);
      let body = pipe_rpc(req.as_slice())?;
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
  }

  pub(crate) async fn list_identities() -> Vec<AgentIdentity> {
    #[cfg(windows)]
    {
      match timeout(AGENT_RPC_TIMEOUT, spawn_blocking(win_pipe::list_identities)).await {
        Ok(Ok(li)) => li,
        _ => Vec::new(),
      }
    }
    #[cfg(not(windows))]
    {
      Vec::new()
    }
  }

  pub(crate) async fn sign_with_agent(
    _key_blob: &[u8],
    _alg_name: &str,
    _data: &[u8],
  ) -> Result<Vec<u8>> {
    #[cfg(windows)]
    {
      let blob = _key_blob.to_vec();
      let alg = _alg_name.to_owned();
      let data = _data.to_vec();
      timeout(
        AGENT_RPC_TIMEOUT,
        spawn_blocking(move || win_pipe::sign_with_agent(&blob, &alg, &data)),
      )
      .await
      .map_err(|_| crate::Error::Timeout)?
      .map_err(|e| crate::Error::Io(e.into()))?
    }
    #[cfg(not(windows))]
    {
      Err(Error::AuthFailed)
    }
  }
}

pub(crate) async fn list_identities() -> Vec<AgentIdentity> {
  imp::list_identities().await
}

pub(crate) async fn sign_with_agent(
  key_blob: &[u8],
  alg_name: &str,
  data: &[u8],
) -> Result<Vec<u8>> {
  imp::sign_with_agent(key_blob, alg_name, data).await
}
