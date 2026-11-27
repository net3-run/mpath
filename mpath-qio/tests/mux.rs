use std::{
  net::{Ipv4Addr, SocketAddr},
  time::Duration,
};

use aok::{OK, Result};
use bytes::Bytes;
use ctor::ctor;
use mpath_core::{Error, MpConfig, Role, StreamClass};
use mpath_link::{LinkAddr, LinkId};
use mpath_obfs::{ObfsKey, ObfsLink};
use mpath_qio::{
  LocalSlabPool, QioLink, QioMpConn, QioMpMux, QioUdpLink, SlabPage, TcpListener, dial_mux_tcp,
};
use qio::Runtime;

#[ctor(unsafe)]
fn init() {
  log_init::init();
}

#[test]
fn mux_multi_session_shared_port_roaming_and_tcp_fallback() -> Result<()> {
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
    let srv_udp_addr =
      LinkAddr::from_socket_addr(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), udp_port));
    let srv_tcp_sa = SocketAddr::new(Ipv4Addr::LOCALHOST.into(), tcp_port);

    // 1. Register 3 independent UUID sessions on the same shared port.
    let key_li = [
      ObfsKey::from_uuid([0x11; 16]),
      ObfsKey::from_uuid([0x22; 16]),
      ObfsKey::from_uuid([0x33; 16]),
    ];
    let srv_h_li = [
      mux.register(key_li[0], MpConfig::default())?,
      mux.register(key_li[1], MpConfig::default())?,
      mux.register(key_li[2], MpConfig::default())?,
    ];
    assert_eq!(mux.session_cnt(), 3);

    let mut cli_li = Vec::with_capacity(3);
    for (idx, key) in key_li.iter().enumerate() {
      let udp = QioUdpLink::bind(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 0))?;
      let obfs = ObfsLink::new(QioLink::Udp(udp), *key, true);
      let conn = QioMpConn::connect(vec![obfs], vec![srv_udp_addr], MpConfig::default())?;
      conn.wait_established(Duration::from_secs(3)).await?;
      srv_h_li[idx]
        .wait_established(Duration::from_secs(3))
        .await?;
      cli_li.push(conn);
    }

    // Wrong UUID packets must be dropped silently without stalling valid sessions.
    let rogue_udp = QioUdpLink::bind(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 0))?;
    let wrong_key = ObfsKey::from_uuid([0xFE; 16]);
    let pool = LocalSlabPool::new(2);
    let mut bad_page = pool.take_for(64).expect("slab");
    bad_page.prepare_len(32);
    let n = wrong_key.seal_into(true, 1, b"bad-pkt", bad_page.as_mut_slice())?;
    bad_page.truncate(n);
    let _ = mpath_link::AsyncLink::<SlabPage>::send_to(&rogue_udp, &srv_udp_addr, bad_page).await;

    // Concurrent Datagram + Stream traffic across all 3 sessions.
    for (idx, cli) in cli_li.iter().enumerate() {
      let payload = Bytes::from(format!("dgram-{idx}"));
      cli.send_datagram(payload.clone()).await?;
      let got = srv_h_li[idx].recv_datagram().await.expect("srv dgram");
      assert_eq!(got, payload);

      let st = cli.open_stream(StreamClass::Highspeed, true).await?;
      cli
        .send(st, Bytes::from(format!("stream-{idx}")), true)
        .await?;
      let chunk = srv_h_li[idx].recv().await.expect("srv stream");
      assert_eq!(chunk.data, Bytes::from(format!("stream-{idx}")));
    }

    // 2. Client 0 roams to a brand new random local UDP port -> 1-RTT reconnect without SSH.
    let new_udp = QioUdpLink::bind(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 0))?;
    let new_obfs = ObfsLink::new(QioLink::Udp(new_udp), key_li[0], true);
    cli_li[0].add_punched_path(mpath_punch::PunchedPath {
      link: new_obfs,
      remote: srv_udp_addr,
      rtt: Duration::from_millis(5),
    })?;
    cli_li[0]
      .send_datagram(Bytes::from_static(b"after-roam"))
      .await?;
    let mut got_roam = None;
    for _ in 0..10 {
      if let Some(d) = srv_h_li[0].recv_datagram().await
        && d.as_ref() == b"after-roam"
      {
        got_roam = Some(d);
        break;
      }
    }
    assert_eq!(got_roam.as_deref(), Some(b"after-roam".as_slice()));

    // 3. Hot-attach shared TCP fallback path on session 1 (simulating blocked UDP).
    let tcp_obfs = dial_mux_tcp(srv_tcp_sa, key_li[1], Duration::from_secs(3)).await?;
    let tcp_remote = LinkAddr::from_tcp_addr(srv_tcp_sa);
    let tcp_qio = ObfsLink::new(QioLink::Tcp(tcp_obfs.into_inner()), key_li[1], true);
    cli_li[1].add_punched_path(mpath_punch::PunchedPath {
      link: tcp_qio,
      remote: tcp_remote,
      rtt: Duration::from_millis(10),
    })?;
    cli_li[1]
      .send_datagram(Bytes::from_static(b"via-shared-tcp"))
      .await?;
    let mut got_tcp = None;
    for _ in 0..10 {
      if let Some(d) = srv_h_li[1].recv_datagram().await
        && d.as_ref() == b"via-shared-tcp"
      {
        got_tcp = Some(d);
        break;
      }
    }
    assert_eq!(got_tcp.as_deref(), Some(b"via-shared-tcp".as_slice()));

    let _ = (Role::Client, LinkId(0));
    for c in cli_li {
      c.close().await?;
    }
    OK
  })
}
