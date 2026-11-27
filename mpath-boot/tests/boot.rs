use std::{
  net::{Ipv4Addr, SocketAddr},
  time::Duration,
};

use aok::{OK, Result};
use bytes::Bytes;
use ctor::ctor;
use mpath_boot::{SharedBootPool, boot_bbb_client, daemon_spray_obfs_punch};
use mpath_core::{Error, MpConfig, Role};
use mpath_link::LinkAddr;
use mpath_nat::NatType;
use mpath_obfs::ObfsKey;
use mpath_pubip::{LocalNetInfo, PubIpSnapshot};
use mpath_punch::{Candidate, DualStackProfile, PunchProfile};
use mpath_qio::{QioMpConn, QioMpMux, QioUdpLink, TcpListener};
use qio::Runtime;

#[ctor(unsafe)]
fn init() {
  log_init::init();
}

#[test]
fn shared_boot_pool_and_obfs_udp_plus_tcp_fallback() -> Result<()> {
  Runtime::new()?.block_on(async {
    let udp_srv = QioUdpLink::bind(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 0))?;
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

    let mux = QioMpMux::new(vec![udp_srv], vec![tcp_srv])?;
    let boot_pool = SharedBootPool::from_parts(
      vec![udp_port],
      Vec::new(),
      Vec::new(),
      Vec::new(),
      tcp_port,
      PubIpSnapshot::default(),
      LocalNetInfo::default(),
    );

    // Case 1: UDP obfuscated bootstrap against SharedBootPool + QioMpMux.
    let key1 = ObfsKey::from_uuid([0xAA; 16]);
    let srv_h1 = mux.register(key1, MpConfig::default())?;
    let srv_prof = boot_pool.build_profile(1, Some(Ipv4Addr::LOCALHOST.into()));
    let tcp_sa = SocketAddr::new(Ipv4Addr::LOCALHOST.into(), tcp_port);

    let (path_li, local_prof) = boot_bbb_client(
      1,
      false,
      &srv_prof,
      Some(tcp_sa),
      Some(Ipv4Addr::LOCALHOST.into()),
      key1,
      Duration::from_secs(3),
    )
    .await?;
    daemon_spray_obfs_punch(&mux, key1.session_id(), &local_prof);
    let cli1 = QioMpConn::from_punched(Role::Client, path_li, MpConfig::default())?;
    cli1.wait_established(Duration::from_secs(3)).await?;
    srv_h1.wait_established(Duration::from_secs(3)).await?;
    cli1.send_datagram(Bytes::from_static(b"boot-udp")).await?;
    assert_eq!(
      srv_h1.recv_datagram().await.as_deref(),
      Some(b"boot-udp".as_slice())
    );
    cli1.close().await?;

    // Case 2: tcp_only bootstrap cleanly falls back to mux shared TCP port.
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
    let (tcp_path_li, _) = boot_bbb_client(
      1,
      true,
      &empty_prof,
      Some(tcp_sa),
      Some(Ipv4Addr::LOCALHOST.into()),
      key2,
      Duration::from_secs(3),
    )
    .await?;
    let cli2 = QioMpConn::from_punched(Role::Client, tcp_path_li, MpConfig::default())?;
    cli2.wait_established(Duration::from_secs(3)).await?;
    srv_h2.wait_established(Duration::from_secs(3)).await?;
    cli2.send_datagram(Bytes::from_static(b"boot-tcp")).await?;
    assert_eq!(
      srv_h2.recv_datagram().await.as_deref(),
      Some(b"boot-tcp".as_slice())
    );
    cli2.close().await?;
    OK
  })
}
