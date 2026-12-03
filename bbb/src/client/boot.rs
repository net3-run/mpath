//! SSH-mediated `bbb --serve-session` bootstrap: punch preparation and transport race.

use std::{
  net::{IpAddr, SocketAddr},
  rc::Rc,
  time::Duration,
};

use hio::{spawn_local, time::timeout};
use mpath_boot::{
  BootCfg, BootConn, CLIENT_GLARE_NONCE, PreparedDualPunch, bind_multi_lane_udp_pool,
  boot_mux_client, dial_mux_tcp_any, extract_tcp_addr_li, extract_udp_addr_li,
  inject_peer_hint_into_prepared, prepare_dual_stack_punch,
};
use mpath_codec::{decode_exact, encode_to_vec};
use mpath_core::MpConfig;
use mpath_ctl::{ControlChannel, ControlMsg};
use mpath_hio::{HioLink, SlabPage};
use mpath_link::LinkAddr;
use mpath_obfs::{ObfsKey, ObfsLink};
use mpath_punch::DualStackProfile;
use mpath_ssh::{SshControlChannel, SshTarget};

use super::{SshClientOpt, connect_single_path};
use crate::{
  Error, Result,
  ipc::SessionMode,
  proto::{BbbSetupAck, BbbSetupReq, MSG_BBB_SETUP, MSG_BBB_SETUP_ACK, decode_vered, encode_vered},
  reconnect::{open_serve_session_ctl, tcp_sim_open_path},
};

async fn tcp_sim_open_over_ctl(
  ctl: &SshControlChannel,
  peer_ip: IpAddr,
  key: ObfsKey,
) -> Result<BootConn<ObfsLink<HioLink, SlabPage>>> {
  let path = tcp_sim_open_path(
    ctl,
    2,
    peer_ip,
    key,
    Duration::from_secs(6),
    Duration::from_secs(6),
  )
  .await?;
  let conn = connect_single_path(path, Duration::from_secs(4)).await?;
  Ok(BootConn::from_conn(conn))
}

fn is_loopback_host(host: &str) -> bool {
  host.eq_ignore_ascii_case("localhost") || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// Bootstraps a multipath [`BootConn`] over SSH (`bbb --serve-session`), keeping
/// background punch lanes running for multipath hot-upgrade. The returned control channel is
/// disposable: the caller closes it once the session is handed off, so no sshd child outlives
/// the bootstrap and roaming recovery always re-authenticates from scratch.
#[doc(hidden)]
pub async fn boot_ssh_bbb_conn(
  target: &SshTarget,
  opt: &SshClientOpt,
  key: ObfsKey,
  mode: SessionMode,
) -> Result<(
  BootConn<ObfsLink<HioLink, SlabPage>>,
  Vec<LinkAddr>,
  Vec<SocketAddr>,
  Rc<SshControlChannel>,
  IpAddr,
)> {
  let uuid = *key.uuid();
  let port_cnt = usize::from(opt.port_cnt).clamp(1, 8);
  let prep_task = if !opt.tcp_only && !is_loopback_host(&target.host) {
    let pool = bind_multi_lane_udp_pool(false, port_cnt, None)?;
    Some(spawn_local(async move {
      prepare_dual_stack_punch(pool, CLIENT_GLARE_NONCE, None).await
    }))
  } else {
    None
  };

  let (ctl, peer_ip) = open_serve_session_ctl(
    target,
    &opt.auth_cfg,
    &opt.remote_bin,
    opt.sock.as_deref(),
    opt.port_cnt,
    opt.daemon_idle_sec,
  )
  .await?;

  let (prep, client_prof_byte_li) = if opt.tcp_only {
    (
      PreparedDualPunch {
        local_prof: DualStackProfile::default(),
        pub_v4_li: Vec::new(),
        pub_v6_li: Vec::new(),
        priv_v4_li: Vec::new(),
        priv_v6_li: Vec::new(),
      },
      Vec::new(),
    )
  } else {
    let mut prep = match prep_task {
      Some(task) => task.await?,
      None => {
        let pool = bind_multi_lane_udp_pool(false, port_cnt, Some(peer_ip))?;
        prepare_dual_stack_punch(pool, CLIENT_GLARE_NONCE, Some(peer_ip)).await
      }
    };
    inject_peer_hint_into_prepared(&mut prep, peer_ip, CLIENT_GLARE_NONCE);
    let prof_byte_li = encode_to_vec(&prep.local_prof, 256)?;
    (prep, prof_byte_li)
  };

  let setup_req = BbbSetupReq {
    uuid,
    mode,
    idle_timeout_sec: opt.timeout_sec,
    port_cnt: opt.port_cnt,
    tcp_only: opt.tcp_only,
    peer_visible_ip: Some(peer_ip),
    client_prof_byte_li,
    // First contact with this uuid: nothing to reuse, the daemon owns session creation.
    rebootstrap: false,
  };
  ctl
    .send(&ControlMsg::new(
      MSG_BBB_SETUP,
      1,
      encode_vered(&setup_req)?,
    ))
    .await?;

  let ack_msg = match timeout(Duration::from_secs(10), ctl.recv()).await {
    Ok(Ok(msg)) => msg,
    Ok(Err(err)) => {
      // A version-skewed remote `bbb --serve-session` dies while decoding the setup payload;
      // surface its stderr instead of the opaque channel error.
      let stderr = ctl.stderr_snapshot().await;
      let stderr = stderr.trim();
      let hint = if stderr.is_empty() {
        String::new()
      } else {
        format!("; remote stderr: {stderr}")
      };
      return Err(Error::Remote(format!(
        "remote bbb closed the bootstrap channel before setup ack ({err}){hint}; the remote bbb \
         binary is likely outdated, reinstall it and retry with `bbb --restart <host>`"
      )));
    }
    Err(_) => return Err(Error::Timeout),
  };
  if ack_msg.kind != MSG_BBB_SETUP_ACK {
    return Err(Error::Cli(
      "unexpected setup acknowledgement from server".into(),
    ));
  }
  let ack: BbbSetupAck = decode_vered(&ack_msg.payload)?;
  if !ack.ok {
    return Err(Error::Remote(ack.err_msg));
  }

  let server_prof: DualStackProfile = decode_exact(&ack.server_prof_byte_li)?;
  let srv_udp_li = extract_udp_addr_li(&server_prof);
  let tcp_sa_li = extract_tcp_addr_li(
    &server_prof,
    Some(peer_ip),
    ack.tcp_v4_port,
    ack.tcp_v6_port,
  );
  let boot_cfg = BootCfg {
    port_cnt: usize::from(opt.port_cnt).clamp(1, 8),
    tcp_conn_cnt: 1,
    tcp_only: opt.tcp_only,
    io_timeout: Duration::from_secs(4),
    udp_punch_timeout: Duration::from_millis(2500),
    mp_cfg: MpConfig {
      idle_timeout: Duration::ZERO,
      ..Default::default()
    },
  };

  // Race 4-lane UDP punch (+ direct TCP fallback); keep SSH control channel open until
  // handshake succeeds so asymmetric NATs can fall back cleanly to synchronized TCP sim-open.
  let boot_res = match boot_mux_client(prep, server_prof, &tcp_sa_li, key, &boot_cfg).await {
    Ok(boot) => match boot.conn.wait_established(Duration::from_secs(3)).await {
      Ok(_) => Ok(boot),
      Err(err) => {
        boot.abort_race();
        Err(err.into())
      }
    },
    Err(err) => Err(err),
  };

  let final_boot = match boot_res {
    Ok(boot) => boot,
    Err(_) => {
      if !opt.tcp_only
        && let Ok(tcp_path) = dial_mux_tcp_any(&tcp_sa_li, key, Duration::from_secs(3)).await
        && let Ok(conn) = connect_single_path(tcp_path, Duration::from_secs(3)).await
      {
        BootConn::from_conn(conn)
      } else {
        tcp_sim_open_over_ctl(&ctl, peer_ip, key).await?
      }
    }
  };

  // The caller may close the control channel once the session is handed off: roaming recovers by
  // re-running this bootstrap over SSH, so the live session never depends on sshd staying up.
  Ok((final_boot, srv_udp_li, tcp_sa_li, ctl, peer_ip))
}
