use std::{path::PathBuf, time::Duration};

use hio::{Runtime, time::timeout};
use mpath_ctl::{ControlChannel, ControlMsg, PeerEndpoint};
use mpath_ssh::StdioControlChannel;

use crate::{
  Error, Result,
  ipc::{
    IpcReq, IpcResp, daemon_extra_arg_li, default_sock_path, ensure_daemon_connected, recv_ipc,
    send_ipc,
  },
  proto::{
    BbbSetupAck, BbbSetupReq, BbbTcpPunchAck, BbbTcpPunchReq, MSG_BBB_SETUP, MSG_BBB_SETUP_ACK,
    MSG_BBB_TCP_PUNCH, MSG_BBB_TCP_PUNCH_ACK, decode_vered, encode_vered,
  },
};

const SERVE_SETUP_TIMEOUT: Duration = Duration::from_secs(10);
/// The client may spend its whole UDP-race + direct-TCP fallback budget (~13s) before it sends
/// the simultaneous-open request, so this window must stay well above that budget.
const TCP_PUNCH_CTL_WAIT: Duration = Duration::from_secs(30);

/// Runs `bbb --serve-session` over stdio `MPCTL1`: forwards setup to the local per-user
/// daemon, relays candidate ports back to the SSH client, optionally relays synchronized
/// TCP simultaneous open if UDP + direct TCP both fail, and exits immediately once client closes SSH.
#[doc(hidden)]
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
  let req: BbbSetupReq = decode_vered(&msg.payload)?;
  let sock_path = default_sock_path(sock_override.map(PathBuf::as_path));
  let port_cnt = req.port_cnt.max(default_port_cnt).clamp(1, 8);
  let extra_arg_li = daemon_extra_arg_li(port_cnt, daemon_idle_sec);

  let mut stream_opt = None;
  let setup_res: Result<BbbSetupAck> = async {
    let mut stream = ensure_daemon_connected(&sock_path, &extra_arg_li).await?;
    send_ipc(
      &mut stream,
      &IpcReq::CreateSession {
        uuid: req.uuid,
        mode: req.mode,
        idle_timeout_sec: req.idle_timeout_sec,
        peer_visible_ip: req.peer_visible_ip,
        client_prof_byte_li: req.client_prof_byte_li,
        rebootstrap: req.rebootstrap,
      },
    )
    .await?;
    let resp: IpcResp = recv_ipc(&mut stream).await?;
    stream_opt = Some(stream);
    match resp {
      IpcResp::SessionCreated {
        ok,
        err_msg,
        server_prof_byte_li,
        tcp_v4_port,
        tcp_v6_port,
        recreated,
      } => Ok(BbbSetupAck {
        ok,
        err_msg,
        server_prof_byte_li,
        tcp_v4_port,
        tcp_v6_port,
        recreated,
      }),
      other => Err(Error::Ipc(format!(
        "unexpected IPC response during CreateSession: {other:?}"
      ))),
    }
  }
  .await;

  let (ack, res) = match setup_res {
    Ok(ack) => (ack, Ok(())),
    Err(err) => (
      BbbSetupAck {
        ok: false,
        err_msg: err.to_string(),
        server_prof_byte_li: Vec::new(),
        tcp_v4_port: 0,
        tcp_v6_port: 0,
        recreated: false,
      },
      Err(err),
    ),
  };
  let ack_byte_li = encode_vered(&ack)?;
  ctl
    .send(&ControlMsg::new(MSG_BBB_SETUP_ACK, msg.req_id, ack_byte_li))
    .await?;
  if res.is_err() || !ack.ok {
    return res;
  }

  // On happy paths client closes SSH immediately (`ctl.recv()` returns Err and we exit at once).
  // Only if BOTH UDP and direct TCP failed does client send `MSG_BBB_TCP_PUNCH`.
  if let Some(mut stream) = stream_opt
    && let Ok(Ok(next_msg)) = timeout(TCP_PUNCH_CTL_WAIT, ctl.recv()).await
    && next_msg.kind == MSG_BBB_TCP_PUNCH
  {
    let req: BbbTcpPunchReq = decode_vered(&next_msg.payload)?;
    send_ipc(
      &mut stream,
      &IpcReq::TcpPunch {
        uuid: req.uuid,
        peer_visible_ip: req.peer_visible_ip,
        client_cand_byte_li: req.cand_byte_li,
      },
    )
    .await?;
    let ack = match recv_ipc::<IpcResp>(&mut stream).await? {
      IpcResp::TcpPunchReady {
        ok,
        err_msg,
        server_cand_byte_li,
      } => BbbTcpPunchAck {
        ok,
        err_msg,
        cand_byte_li: server_cand_byte_li,
      },
      other => BbbTcpPunchAck {
        ok: false,
        err_msg: format!("unexpected IPC response during TcpPunch: {other:?}"),
        cand_byte_li: Vec::new(),
      },
    };
    let ack_byte_li = encode_vered(&ack)?;
    let _ = ctl
      .send(&ControlMsg::new(
        MSG_BBB_TCP_PUNCH_ACK,
        next_msg.req_id,
        ack_byte_li,
      ))
      .await;
  }
  Ok(())
}

/// Stdio entry point invoked directly by remote `sshd`.
pub(crate) fn run_serve_session_stdio(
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
