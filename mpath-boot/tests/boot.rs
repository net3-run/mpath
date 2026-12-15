use std::{
  net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
  time::{Duration, Instant},
};

use aok::{OK, Result};
use bytes::Bytes;
use ctor::ctor;
use hio::{
  Runtime,
  chan::{AsyncRx, MAsyncTx, mpsc},
  current_net_core, join, spawn_local,
  sync::Mutex,
  tcp::TcpListener as HioTcpListener,
  time::timeout,
};
use mpath_boot::{
  AeadCarrier, BootCfg, BootPortSpec, CLIENT_GLARE_NONCE, Error as BootError, OVERLAY_INITIAL_MTU,
  ObfsCarrier, PeerBootSpec, PlainCarrier, SharedBootPool, bind_multi_lane_udp_pool,
  bind_pool_best_effort, boot_client_p2p, boot_mux_client, boot_server_p2p, dial_mux_tcp_any,
  discover_local_ip, extract_tcp_addr_li, extract_udp_addr_li, inject_peer_hint_into_prepared,
  mux_daemon_spray, obfs_tcp_sim_open, prepare_dual_stack_punch, prepare_tcp_punch,
  race_dual_stack_udp, roam_obfs_udp,
};
use mpath_core::{Error, MpConfig, Role};
use mpath_ctl::{ControlChannel, ControlMsg, Error as CtlError, PeerEndpoint, Result as CtlResult};
use mpath_hio::{HioLink, HioMpConn, HioMpMux, HioUdpLink, TcpListener};
use mpath_link::{AsyncLink, LinkAddr};
use mpath_nat::NatType;
use mpath_obfs::{ObfsKey, ObfsLink};
use mpath_pubip::{LocalNetInfo, PubIpSnapshot};
use mpath_punch::{Candidate, DualStackProfile, PunchProfile, PunchedPath};

#[ctor(unsafe)]
fn init() {
  log_init::init();
}

struct MemCtl {
  ep: PeerEndpoint,
  tx: MAsyncTx<mpsc::Ring<ControlMsg>>,
  rx: Mutex<AsyncRx<mpsc::Ring<ControlMsg>>>,
}

impl ControlChannel for MemCtl {
  fn remote_endpoint(&self) -> &PeerEndpoint {
    &self.ep
  }

  async fn send(&self, msg: &ControlMsg) -> CtlResult<()> {
    self
      .tx
      .send(msg.clone())
      .await
      .map_err(|_| CtlError::Closed)
  }

  async fn recv(&self) -> CtlResult<ControlMsg> {
    self
      .rx
      .lock()
      .await
      .recv()
      .await
      .map_err(|_| CtlError::Closed)
  }

  async fn close(&self) -> CtlResult<()> {
    Ok(())
  }
}

fn mem_ctl_pair() -> (MemCtl, MemCtl) {
  let (tx_a, rx_b) = mpsc::bounded_async(32);
  let (tx_b, rx_a) = mpsc::bounded_async(32);
  (
    MemCtl {
      ep: PeerEndpoint::ssh(b"cli"),
      tx: tx_a,
      rx: Mutex::new(rx_a),
    },
    MemCtl {
      ep: PeerEndpoint::ssh(b"srv"),
      tx: tx_b,
      rx: Mutex::new(rx_b),
    },
  )
}

#[test]
fn tcp_race_returns_when_every_candidate_rejects() -> Result<()> {
  Runtime::new()?.block_on(async {
    let listener = HioTcpListener::bind(
      current_net_core(),
      SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
    )?;
    let addr = listener.local_addr()?;
    let reject = spawn_local(async move {
      for _ in 0..2 {
        drop(listener.accept().await?);
      }
      OK
    });
    let key = ObfsKey::from_uuid([0xAB; 16]);
    // The outer bound catches a sender kept alive by the waiting task.
    let (result, rejected) = timeout(
      Duration::from_secs(3),
      join(
        dial_mux_tcp_any(&[addr, addr], key, Duration::from_secs(30)),
        reject,
      ),
    )
    .await
    .map_err(|_| BootError::Timeout)?;
    rejected??;
    assert!(matches!(result, Err(BootError::Timeout)));
    OK
  })
}

#[test]
fn shared_boot_pool_obfs_dual_race_and_tcp_fallback() -> Result<()> {
  Runtime::new()?.block_on(async {
    let udp_srv = HioUdpLink::bind(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 0))?;
    let udp_port = udp_srv
      .local()
      .to_socket_addr()
      .map_err(|_| Error::NoPath)?
      .port();
    let tcp_srv = TcpListener::bind(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 0)).await?;
    let tcp_port = tcp_srv
      .local_addr()
      .to_socket_addr()
      .map_err(|_| Error::NoPath)?
      .port();

    let mux = HioMpMux::new(vec![udp_srv], vec![tcp_srv])?;
    let local_net = LocalNetInfo {
      overlay_v4_li: vec![Ipv4Addr::new(100, 64, 10, 2)],
      lan_v4_li: vec![Ipv4Addr::new(192, 168, 1, 50)],
      ..LocalNetInfo::default()
    };
    let boot_pool = SharedBootPool::from_parts(
      BootPortSpec {
        udp_v4_port_li: vec![udp_port],
        udp_v6_port_li: Vec::new(),
        priv_v4_port_li: vec![udp_port],
        priv_v6_port_li: Vec::new(),
        tcp_v4_port: tcp_port,
        tcp_v6_port: 0,
      },
      PubIpSnapshot::default(),
      local_net,
    );

    // Case 1: ObfsCarrier 4-lane DualPunchRace + hot-attach onto SharedBootPool + HioMpMux.
    let key1 = ObfsKey::from_uuid([0xAA; 16]);
    let srv_h1 = mux.register(key1, MpConfig::default())?;
    let srv_prof = boot_pool.build_profile(1, Some(Ipv4Addr::LOCALHOST.into()));
    let lo_pool = bind_multi_lane_udp_pool(false, 2, Some(Ipv4Addr::LOCALHOST.into()))?;
    let prep = prepare_dual_stack_punch(
      lo_pool,
      CLIENT_GLARE_NONCE,
      Some(Ipv4Addr::LOCALHOST.into()),
    )
    .await;
    let tcp_addr_li = extract_tcp_addr_li(&srv_prof, Some(Ipv4Addr::LOCALHOST.into()), tcp_port, 0);
    mux_daemon_spray(&mux, key1.session_id(), &srv_prof, &prep.local_prof);

    let boot1 = boot_mux_client(
      prep,
      srv_prof.clone(),
      &tcp_addr_li,
      key1,
      &BootCfg {
        io_timeout: Duration::from_secs(3),
        ..BootCfg::default()
      },
    )
    .await?;
    let (cli1, _race1, _) = boot1.into_parts();
    cli1.wait_established(Duration::from_secs(3)).await?;
    srv_h1.wait_established(Duration::from_secs(3)).await?;
    cli1.send_datagram(Bytes::from_static(b"boot-udp")).await?;
    assert_eq!(
      srv_h1.recv_datagram().await.as_deref(),
      Some(b"boot-udp".as_slice())
    );

    // Case 1b: roam_obfs_udp recovers fresh UDP path seamlessly.
    let roamed = roam_obfs_udp(
      &extract_udp_addr_li(&srv_prof),
      key1,
      Duration::from_secs(2),
    )
    .await;
    assert!(
      !roamed.is_empty(),
      "roam_obfs_udp should punch fresh loopback path"
    );
    cli1.add_punched_path_li(roamed);
    cli1.close().await?;

    // Case 2: tcp_only bootstrap cleanly falls back to dial_mux_tcp_any.
    let key2 = ObfsKey::from_uuid([0xBB; 16]);
    let srv_h2 = mux.register(key2, MpConfig::default())?;
    let empty_prof = DualStackProfile {
      v4: Some(PunchProfile::new(
        NatType::FullCone,
        0,
        1,
        vec![Candidate {
          addr: LinkAddr::from_socket_addr(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), udp_port)),
          priority: 100,
          reflexive: false,
        }],
      )),
      v6: None,
      private_v4: None,
      private_v6: None,
    };
    let prep2_pool = bind_multi_lane_udp_pool(true, 1, None)?;
    let prep2 = prepare_dual_stack_punch(prep2_pool, CLIENT_GLARE_NONCE, None).await;
    let boot2 = boot_mux_client(
      prep2,
      empty_prof,
      &tcp_addr_li,
      key2,
      &BootCfg {
        tcp_only: true,
        io_timeout: Duration::from_secs(3),
        ..BootCfg::default()
      },
    )
    .await?;
    let (cli2, _race2, _) = boot2.into_parts();
    cli2.wait_established(Duration::from_secs(3)).await?;
    srv_h2.wait_established(Duration::from_secs(3)).await?;
    cli2.send_datagram(Bytes::from_static(b"boot-tcp")).await?;
    assert_eq!(
      srv_h2.recv_datagram().await.as_deref(),
      Some(b"boot-tcp".as_slice())
    );
    cli2.close().await?;

    // Case 3: Synchronized TCP simultaneous open attaches directly into HioMpMux.
    let key3 = ObfsKey::from_uuid([0xCC; 16]);
    let srv_h3 = mux.register(key3, MpConfig::default())?;
    let lo_ip: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let cli_tcp_prep = prepare_tcp_punch(lo_ip, 2).await;
    let srv_tcp_prep = prepare_tcp_punch(lo_ip, 1).await;
    let (cli_res, srv_res) = join(
      obfs_tcp_sim_open(
        cli_tcp_prep.local_bind,
        &srv_tcp_prep.cand.addr_li,
        key3,
        true,
        Duration::from_secs(3),
      ),
      obfs_tcp_sim_open(
        srv_tcp_prep.local_bind,
        &cli_tcp_prep.cand.addr_li,
        key3,
        false,
        Duration::from_secs(3),
      ),
    )
    .await;
    let (cli_tcp, cli_remote, cli_rtt) = cli_res?;
    let (srv_tcp, ..) = srv_res?;
    mux.attach_tcp_link(key3.session_id(), srv_tcp)?;
    let cli3 = HioMpConn::from_punched(
      Role::Client,
      vec![PunchedPath {
        link: ObfsLink::new(HioLink::Tcp(cli_tcp), key3, true),
        remote: cli_remote,
        rtt: cli_rtt,
      }],
      MpConfig::default(),
    )?;
    cli3.wait_established(Duration::from_secs(3)).await?;
    srv_h3.wait_established(Duration::from_secs(3)).await?;
    cli3
      .send_datagram(Bytes::from_static(b"sim-open-tcp"))
      .await?;
    assert_eq!(
      srv_h3.recv_datagram().await.as_deref(),
      Some(b"sim-open-tcp".as_slice())
    );
    cli3.close().await?;

    // Case 4: Shared-pool UDP attach_udp_link delivers datagrams to registered session.
    let key4 = ObfsKey::from_uuid([0xDD; 16]);
    let srv_h4 = mux.register(key4, MpConfig::default())?;
    let extra_srv_udp = HioUdpLink::bind(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 0))?;
    let extra_srv_sa = extra_srv_udp
      .local()
      .to_socket_addr()
      .map_err(|_| Error::NoPath)?;
    let extra_cli_udp = HioUdpLink::bind(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 0))?;
    let extra_cli_sa = *extra_cli_udp.local();
    mux.attach_udp_link(key4.session_id(), extra_srv_udp, extra_cli_sa)?;
    let cli4 = HioMpConn::from_punched(
      Role::Client,
      vec![PunchedPath {
        link: ObfsLink::new(HioLink::Udp(extra_cli_udp), key4, true),
        remote: LinkAddr::from_socket_addr(extra_srv_sa),
        rtt: Duration::from_millis(1),
      }],
      MpConfig::default(),
    )?;
    cli4.wait_established(Duration::from_secs(3)).await?;
    srv_h4.wait_established(Duration::from_secs(3)).await?;
    cli4
      .send_datagram(Bytes::from_static(b"sym-attach-udp"))
      .await?;
    assert_eq!(
      srv_h4.recv_datagram().await.as_deref(),
      Some(b"sym-attach-udp".as_slice())
    );
    cli4.close().await?;

    // Case 5: Direct P2P PlainCarrier facade (used by msync).
    let (ctl_cli, ctl_srv) = mem_ctl_pair();
    let p2p_pool = bind_multi_lane_udp_pool(false, 2, Some(lo_ip))?;
    let p2p_tcp = HioTcpListener::bind(current_net_core(), SocketAddr::new(lo_ip, 0))?;
    let p2p_tcp_port = p2p_tcp.local_addr()?.port();
    let p2p_udp_port_li: Vec<u16> = p2p_pool
      .pub_v4_li
      .iter()
      .filter_map(|l| l.local().to_socket_addr().ok().map(|sa| sa.port()))
      .collect();
    let cli_pool = bind_multi_lane_udp_pool(false, 2, Some(lo_ip))?;
    let cli_prep = prepare_dual_stack_punch(cli_pool, CLIENT_GLARE_NONCE, Some(lo_ip)).await;
    let boot_cfg = BootCfg {
      io_timeout: Duration::from_secs(3),
      ..BootCfg::default()
    };
    let srv_peer = PeerBootSpec {
      peer_ip: Some(lo_ip),
      peer_udp_port_li: Vec::new(),
      peer_tcp_port: 0,
      session_token: 777,
      tcp_auth_tok: [0x55; 32],
    };
    let cli_peer = PeerBootSpec {
      peer_ip: Some(lo_ip),
      peer_udp_port_li: p2p_udp_port_li,
      peer_tcp_port: p2p_tcp_port,
      session_token: 777,
      tcp_auth_tok: [0x55; 32],
    };
    let srv_task = spawn_local(async move {
      boot_server_p2p(
        &ctl_srv,
        PlainCarrier,
        Some(p2p_pool),
        p2p_tcp,
        &srv_peer,
        &boot_cfg,
      )
      .await
    });
    let cli_boot = boot_client_p2p(
      &ctl_cli,
      PlainCarrier,
      Some(cli_prep),
      &cli_peer,
      &BootCfg {
        io_timeout: Duration::from_secs(3),
        ..BootCfg::default()
      },
    )
    .await?;
    let srv_boot = srv_task.await??;
    cli_boot
      .conn()
      .wait_established(Duration::from_secs(3))
      .await?;
    srv_boot
      .conn()
      .wait_established(Duration::from_secs(3))
      .await?;
    cli_boot
      .conn()
      .send_datagram(Bytes::from_static(b"p2p-ok"))
      .await?;
    assert_eq!(
      srv_boot.conn().recv_datagram().await.as_deref(),
      Some(b"p2p-ok".as_slice())
    );
    cli_boot.conn().close().await?;

    // Case 5b: AeadCarrier shares its two directional AES-256 key schedules across
    // every punched UDP socket instead of expanding them per socket.
    let (ctl_cli_aead, ctl_srv_aead) = mem_ctl_pair();
    let srv_pool_aead = bind_multi_lane_udp_pool(false, 2, Some(lo_ip))?;
    let srv_tcp_aead = HioTcpListener::bind(current_net_core(), SocketAddr::new(lo_ip, 0))?;
    let srv_udp_aead_port_li: Vec<u16> = srv_pool_aead
      .pub_v4_li
      .iter()
      .filter_map(|l| l.local().to_socket_addr().ok().map(|sa| sa.port()))
      .collect();
    let aead_cfg = BootCfg {
      io_timeout: Duration::from_secs(3),
      ..BootCfg::default()
    };
    let aead_sid = [0x5A; 16];
    let c2s_key = [0x11; 32];
    let s2c_key = [0x22; 32];
    let cli_pool_aead = bind_multi_lane_udp_pool(false, 2, Some(lo_ip))?;
    let cli_prep_aead =
      prepare_dual_stack_punch(cli_pool_aead, CLIENT_GLARE_NONCE, Some(lo_ip)).await;
    let srv_peer_aead = PeerBootSpec {
      peer_ip: Some(lo_ip),
      peer_udp_port_li: Vec::new(),
      peer_tcp_port: 0,
      session_token: 888,
      tcp_auth_tok: [0x66; 32],
    };
    let cli_peer_aead = PeerBootSpec {
      peer_ip: Some(lo_ip),
      peer_udp_port_li: srv_udp_aead_port_li,
      peer_tcp_port: 0,
      session_token: 888,
      tcp_auth_tok: [0x66; 32],
    };
    let srv_cfg_aead = aead_cfg.clone();
    let srv_task_aead = spawn_local(async move {
      boot_server_p2p(
        &ctl_srv_aead,
        AeadCarrier::server(aead_sid, c2s_key, s2c_key),
        Some(srv_pool_aead),
        srv_tcp_aead,
        &srv_peer_aead,
        &srv_cfg_aead,
      )
      .await
    });
    let cli_boot_aead = boot_client_p2p(
      &ctl_cli_aead,
      AeadCarrier::client(aead_sid, c2s_key, s2c_key),
      Some(cli_prep_aead),
      &cli_peer_aead,
      &aead_cfg,
    )
    .await?;
    let srv_boot_aead = srv_task_aead.await??;
    cli_boot_aead
      .conn()
      .wait_established(Duration::from_secs(3))
      .await?;
    srv_boot_aead
      .conn()
      .wait_established(Duration::from_secs(3))
      .await?;
    cli_boot_aead
      .conn()
      .send_datagram(Bytes::from_static(b"aead-shared"))
      .await?;
    assert_eq!(
      srv_boot_aead.conn().recv_datagram().await.as_deref(),
      Some(b"aead-shared".as_slice())
    );
    cli_boot_aead.conn().close().await?;

    // Case 6: Private/overlay pool profile separation & MTU override.
    let v4_li = bind_pool_best_effort(lo_ip, 1, OVERLAY_INITIAL_MTU);
    assert_eq!(v4_li[0].meta().mtu, OVERLAY_INITIAL_MTU);
    let ln = LocalNetInfo {
      overlay_v4_li: vec![Ipv4Addr::new(100, 64, 10, 2)],
      lan_v4_li: vec![Ipv4Addr::new(192, 168, 1, 50)],
      overlay_v6_li: vec![Ipv6Addr::new(0xfd7a, 0x115c, 0xa1e0, 0, 0, 0, 0, 1)],
      ..LocalNetInfo::default()
    };
    let priv_pool = SharedBootPool::from_parts(
      BootPortSpec {
        udp_v4_port_li: vec![5001],
        udp_v6_port_li: Vec::new(),
        priv_v4_port_li: vec![5002],
        priv_v6_port_li: vec![5003],
        tcp_v4_port: 6001,
        tcp_v6_port: 6002,
      },
      PubIpSnapshot::default(),
      ln,
    );
    let priv_prof = priv_pool.build_profile(9, Some(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8))));
    assert!(priv_prof.private_v4.is_some());
    assert!(priv_prof.private_v6.is_some());
    let _ = (
      ObfsCarrier::client(key1),
      race_dual_stack_udp::<PlainCarrier>,
    );

    // Case 7: inject_peer_hint_into_prepared updates loopback and remote peer profiles.
    let lo_pool = bind_multi_lane_udp_pool(false, 1, None)?;
    let mut lo_prep = prepare_dual_stack_punch(lo_pool, CLIENT_GLARE_NONCE, Some(lo_ip)).await;
    inject_peer_hint_into_prepared(&mut lo_prep, IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)), 77);
    assert!(extract_udp_addr_li(&lo_prep.local_prof).iter().any(|a| {
      a.to_socket_addr()
        .is_ok_and(|sa| sa.ip() == IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)))
    }));
    inject_peer_hint_into_prepared(&mut lo_prep, lo_ip, 77);
    assert!(lo_prep.local_prof.private_v4.is_none());
    assert!(
      extract_udp_addr_li(&lo_prep.local_prof)
        .iter()
        .all(|a| a.to_socket_addr().is_ok_and(|sa| sa.ip().is_loopback()))
    );

    // Case 8: prepare_tcp_punch skips STUN immediately on loopback peers (including 127.0.0.2 / ::1).
    for target in [
      IpAddr::V4(Ipv4Addr::LOCALHOST),
      IpAddr::V4(Ipv4Addr::new(127, 0, 0, 2)),
      IpAddr::V6(Ipv6Addr::LOCALHOST),
    ] {
      let started = Instant::now();
      let prep = prepare_tcp_punch(target, 42).await;
      let elapsed = started.elapsed();
      assert!(
        elapsed < Duration::from_millis(500),
        "loopback prepare_tcp_punch for {target} unexpectedly waited on STUN ({elapsed:?})"
      );
      let bind_sa = prep.local_bind.to_socket_addr()?;
      assert!(
        bind_sa.ip().is_loopback(),
        "loopback target {target} bound non-loopback {bind_sa}"
      );
      assert!(!prep.cand.addr_li.is_empty());
      assert!(
        prep
          .cand
          .addr_li
          .iter()
          .all(|a| a.to_socket_addr().is_ok_and(|sa| sa.ip().is_loopback()))
      );
    }

    // Case 9: Unspecified peer IPs never probe OS routing via `discover_local_ip`.
    assert!(discover_local_ip(IpAddr::V4(Ipv4Addr::UNSPECIFIED)).is_none());
    assert!(discover_local_ip(IpAddr::V6(Ipv6Addr::UNSPECIFIED)).is_none());

    // Case 10: Happy Eyeballs direct TCP fallback completes fast on BOTH client and server
    // when UDP is blackholed (without waiting out the full UDP punch window or timing out).
    let (ctl_cli_he, ctl_srv_he) = mem_ctl_pair();
    let he_srv_pool = bind_multi_lane_udp_pool(true, 1, None)?;
    let he_srv_tcp = HioTcpListener::bind(current_net_core(), SocketAddr::new(lo_ip, 0))?;
    let he_tcp_port = he_srv_tcp.local_addr()?.port();
    let he_cli_pool = bind_multi_lane_udp_pool(false, 1, Some(lo_ip))?;
    let he_cli_prep = prepare_dual_stack_punch(he_cli_pool, CLIENT_GLARE_NONCE, Some(lo_ip)).await;
    let he_cfg = BootCfg {
      io_timeout: Duration::from_secs(4),
      udp_punch_timeout: Duration::from_secs(3),
      ..BootCfg::default()
    };
    let he_srv_peer = PeerBootSpec {
      peer_ip: Some(lo_ip),
      peer_udp_port_li: Vec::new(),
      peer_tcp_port: 0,
      session_token: 999,
      tcp_auth_tok: [0x77; 32],
    };
    let he_cli_peer = PeerBootSpec {
      peer_ip: Some(lo_ip),
      peer_udp_port_li: Vec::new(),
      peer_tcp_port: he_tcp_port,
      session_token: 999,
      tcp_auth_tok: [0x77; 32],
    };
    let he_srv_cfg = he_cfg.clone();
    let he_started = Instant::now();
    let he_srv_task = spawn_local(async move {
      boot_server_p2p(
        &ctl_srv_he,
        PlainCarrier,
        Some(he_srv_pool),
        he_srv_tcp,
        &he_srv_peer,
        &he_srv_cfg,
      )
      .await
    });
    let he_cli_boot = boot_client_p2p(
      &ctl_cli_he,
      PlainCarrier,
      Some(he_cli_prep),
      &he_cli_peer,
      &he_cfg,
    )
    .await?;
    let he_srv_boot = he_srv_task.await??;
    assert!(
      he_started.elapsed() < Duration::from_millis(1500),
      "Happy Eyeballs TCP fallback took {:?}",
      he_started.elapsed()
    );
    he_cli_boot
      .conn()
      .wait_established(Duration::from_secs(2))
      .await?;
    he_srv_boot
      .conn()
      .wait_established(Duration::from_secs(2))
      .await?;
    he_cli_boot
      .conn()
      .send_datagram(Bytes::from_static(b"happy-eyeballs-tcp"))
      .await?;
    assert_eq!(
      he_srv_boot.conn().recv_datagram().await.as_deref(),
      Some(b"happy-eyeballs-tcp".as_slice())
    );
    he_cli_boot.conn().close().await?;
    OK
  })
}
