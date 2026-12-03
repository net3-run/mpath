//! Local daemon session management: `--ls`, `--kill <id>` and `--attach <id>`.

use std::{
  net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
  path::PathBuf,
  time::Duration,
};

use bbb_term::PredictMode;
use hio::{Runtime, net::current_net_core, uds::UnixStream};
use mpath_boot::extract_udp_addr_li;
use mpath_codec::decode_exact;
use mpath_obfs::ObfsKey;
use mpath_punch::DualStackProfile;
use sonic_rs::{Value, json};

use crate::{
  Error, Result,
  cli::encode_uuid_hex,
  client::{self, ClientConn},
  ipc::{
    IpcReq, IpcResp, MODE_TAG_EXEC, MODE_TAG_PTY, SessionInfo, default_sock_path, recv_ipc,
    send_ipc,
  },
};

const ATTACH_DIAL_TIMEOUT: Duration = Duration::from_secs(5);

/// Lists the live sessions of the local daemon.
pub(crate) fn run_list(sock: Option<PathBuf>, json_mode: bool) -> Result<()> {
  let sock_path = default_sock_path(sock.as_deref());
  let connect_path = sock_path.clone();
  let session_li = Runtime::new()?.block_on(async move {
    let mut stream = UnixStream::connect(current_net_core(), &connect_path).await?;
    send_ipc(&mut stream, &IpcReq::ListSession).await?;
    match recv_ipc::<IpcResp>(&mut stream).await? {
      IpcResp::SessionList { session_li } => Ok::<_, Error>(session_li),
      other => Err(Error::Ipc(format!("unexpected ipc response: {other:?}"))),
    }
  })?;
  if json_mode {
    let value_li: Vec<_> = session_li.iter().map(session_json).collect();
    let text = sonic_rs::to_string(&value_li)
      .map_err(|err| Error::Ipc(format!("json encode failed: {err}")))?;
    println!("{text}");
    return Ok(());
  }
  if session_li.is_empty() {
    println!("bbb: no live sessions on {}", sock_path.display());
    return Ok(());
  }
  for info in &session_li {
    println!(
      "{}  {}  created_unix={}",
      encode_uuid_hex(&info.uuid),
      kind_name(info.mode_tag),
      info.created_unix
    );
  }
  Ok(())
}

fn session_json(info: &SessionInfo) -> Value {
  json!({
    "id": encode_uuid_hex(&info.uuid),
    "kind": kind_name(info.mode_tag),
    "created_unix": info.created_unix,
  })
}

const fn kind_name(mode_tag: u8) -> &'static str {
  match mode_tag {
    MODE_TAG_PTY => "pty",
    MODE_TAG_EXEC => "exec",
    _ => "unknown",
  }
}

/// Terminates one live session without stopping the daemon.
pub(crate) fn run_kill(sock: Option<PathBuf>, uuid: [u8; 16]) -> Result<()> {
  let sock_path = default_sock_path(sock.as_deref());
  Runtime::new()?.block_on(async move {
    let mut stream = UnixStream::connect(current_net_core(), &sock_path).await?;
    send_ipc(&mut stream, &IpcReq::KillSession { uuid }).await?;
    match recv_ipc::<IpcResp>(&mut stream).await? {
      IpcResp::SessionKilled { ok: true, .. } => Ok::<_, Error>(()),
      IpcResp::SessionKilled { err_msg, .. } => Err(Error::Ipc(err_msg)),
      other => Err(Error::Ipc(format!("unexpected ipc response: {other:?}"))),
    }
  })?;
  println!("bbb: killed session {}", encode_uuid_hex(&uuid));
  Ok(())
}

/// Attaches to a live local session over the daemon's loopback TCP/UDP listener.
pub(crate) fn run_attach(
  sock: Option<PathBuf>,
  uuid: [u8; 16],
  predict: PredictMode,
) -> Result<i32> {
  let sock_path = default_sock_path(sock.as_deref());
  Runtime::new()?.block_on(async move {
    let mut stream = UnixStream::connect(current_net_core(), &sock_path).await?;
    send_ipc(
      &mut stream,
      &IpcReq::AttachSession {
        uuid,
        peer_visible_ip: Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
        client_prof_byte_li: Vec::new(),
      },
    )
    .await?;
    let (transport_uuid, prof_byte_li, tcp_v4_port, tcp_v6_port, mode) =
      match recv_ipc::<IpcResp>(&mut stream).await? {
        IpcResp::SessionAttached {
          ok: true,
          transport_uuid,
          server_prof_byte_li,
          tcp_v4_port,
          tcp_v6_port,
          mode,
          ..
        } => (
          transport_uuid,
          server_prof_byte_li,
          tcp_v4_port,
          tcp_v6_port,
          mode,
        ),
        IpcResp::SessionAttached { err_msg, .. } => {
          return Err(Error::Ipc(format!("attach failed: {err_msg}")));
        }
        other => return Err(Error::Ipc(format!("unexpected ipc response: {other:?}"))),
      };
    let key = ObfsKey::from_uuid(transport_uuid);
    let (conn, tcp_only) = connect_local(key, &prof_byte_li, tcp_v4_port, tcp_v6_port).await?;
    client::run_attached_client(conn, key, uuid, mode, predict, tcp_only).await
  })
}

async fn connect_local(
  key: ObfsKey,
  prof_byte_li: &[u8],
  tcp_v4_port: u16,
  tcp_v6_port: u16,
) -> Result<(ClientConn, bool)> {
  // Prefer the daemon's reliable TCP listener; punched UDP is only a fallback for
  // deployments that disable TCP.
  let tcp_port = if tcp_v4_port != 0 {
    tcp_v4_port
  } else {
    tcp_v6_port
  };
  if tcp_port != 0 {
    let ip = if tcp_v4_port != 0 {
      IpAddr::V4(Ipv4Addr::LOCALHOST)
    } else {
      IpAddr::V6(Ipv6Addr::LOCALHOST)
    };
    let sa = SocketAddr::new(ip, tcp_port);
    return Ok((
      client::connect_tcp_path(sa, key, ATTACH_DIAL_TIMEOUT).await?,
      true,
    ));
  }

  let prof: DualStackProfile = decode_exact(prof_byte_li)?;
  let sa = extract_udp_addr_li(&prof)
    .into_iter()
    .find_map(|addr| addr.to_socket_addr().ok())
    .ok_or_else(|| Error::Ipc("daemon advertised no attachable address".to_owned()))?;
  Ok((client::connect_udp_only(sa, key).await?, false))
}
