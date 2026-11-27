use std::{path::PathBuf, time::Duration};

use mpath_ctl::{ControlChannel, ControlMsg, PeerEndpoint, decode_payload, encode_payload_vec};
use mpath_ssh::StdioControlChannel;
use qio::{Runtime, time::timeout};

use crate::{
  Error, Result,
  ipc::{IpcReq, IpcResp, default_sock_path, ensure_daemon_connected, recv_ipc, send_ipc},
  proto::{BbbSetupAck, BbbSetupReq, MSG_BBB_SETUP, MSG_BBB_SETUP_ACK},
};

const SERVE_SETUP_TIMEOUT: Duration = Duration::from_secs(10);

/// Runs `bbb --serve-session` over stdio `MPCTL1`: forwards setup to the local per-user
/// daemon, relays candidate ports back to the SSH client, and exits immediately so SSH closes.
pub async fn serve_session_over_ctl<C: ControlChannel>(
  ctl: &C,
  sock_override: Option<&PathBuf>,
  default_port_cnt: u16,
  daemon_idle_sec: u64,
) -> Result<()> {
  let msg = timeout(SERVE_SETUP_TIMEOUT, ctl.recv())
    .await
    .map_err(|_| Error::Timeout)??;
  if msg.kind != MSG_BBB_SETUP {
    return Err(Error::Cli("unexpected initial MPCTL1 message kind".into()));
  }
  let req: BbbSetupReq = decode_payload(&msg.payload)?;
  let sock_path = default_sock_path(sock_override.map(PathBuf::as_path));
  let port_cnt = req.port_cnt.max(default_port_cnt).clamp(1, 8);
  let extra_args = [
    "--ports".to_string(),
    port_cnt.to_string(),
    "--daemon-idle".to_string(),
    daemon_idle_sec.to_string(),
  ];

  let mut stream = ensure_daemon_connected(&sock_path, &extra_args).await?;
  send_ipc(
    &mut stream,
    &IpcReq::CreateSession {
      uuid: req.uuid,
      mode: req.mode,
      idle_timeout_sec: req.idle_timeout_sec,
      peer_visible_ip: req.peer_visible_ip,
      client_prof_byte_li: req.client_prof_byte_li,
    },
  )
  .await?;
  let resp: IpcResp = recv_ipc(&mut stream).await?;
  let ack = match resp {
    IpcResp::SessionCreated {
      ok,
      err_msg,
      server_prof_byte_li,
      tcp_port,
    } => BbbSetupAck {
      ok,
      err_msg,
      server_prof_byte_li,
      tcp_port,
    },
    IpcResp::Pong { .. } => {
      return Err(Error::Ipc(
        "unexpected Ping response during CreateSession".into(),
      ));
    }
  };
  let ack_bytes = encode_payload_vec(&ack)?;
  ctl
    .send(&ControlMsg::new(MSG_BBB_SETUP_ACK, msg.req_id, ack_bytes))
    .await?;
  Ok(())
}

/// Stdio entry point invoked directly by remote `sshd`.
pub fn run_serve_session_stdio(
  sock_override: Option<PathBuf>,
  default_port_cnt: u16,
  daemon_idle_sec: u64,
) -> Result<()> {
  let ep = PeerEndpoint::ssh(b"bbb-serve-session");
  let ctl = StdioControlChannel::stdio(ep)?;
  Runtime::new()?.block_on(async move {
    let res = serve_session_over_ctl(
      &ctl,
      sock_override.as_ref(),
      default_port_cnt,
      daemon_idle_sec,
    )
    .await;
    let _ = ctl.close().await;
    res
  })
}
