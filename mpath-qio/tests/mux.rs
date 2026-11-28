use std::{
  net::{Ipv4Addr, SocketAddr},
  time::{Duration, Instant},
};

use aok::{OK, Result};
use bytes::Bytes;
use ctor::ctor;
use ihash::{HashSet, HashSetExt};
use mpath_core::{Error, MpConfig, Role, StreamClass};
use mpath_link::{AsyncLink, LinkAddr, LinkId};
use mpath_obfs::{OBFS_HDR_LEN, ObfsKey, ObfsLink};
use mpath_punch::{PUNCH_PKT_LEN, PunchPacket};
use mpath_qio::{
  LocalSlabPool, QioLink, QioMpConn, QioMpMux, QioUdpLink, SlabPage, TcpListener, dial_mux_tcp,
};
use qio::{
  Runtime,
  time::{sleep, timeout},
  yield_now,
};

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

#[test]
fn mux_drop_handle_cleans_up_without_tick_and_isolates_corrupt() -> Result<()> {
  Runtime::new()?.block_on(async {
    let udp_srv = QioUdpLink::bind(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 0))?;
    let srv_addr = *udp_srv.local();
    let mux = QioMpMux::new(vec![udp_srv], Vec::new())?;
    let key = ObfsKey::from_uuid([0xAA; 16]);
    let srv_h = mux.register(key, MpConfig::default())?;
    let cli = QioMpConn::connect(
      vec![ObfsLink::new(
        QioLink::Udp(QioUdpLink::bind(SocketAddr::new(
          Ipv4Addr::LOCALHOST.into(),
          0,
        ))?),
        key,
        true,
      )],
      vec![srv_addr],
      MpConfig::default(),
    )?;
    cli.wait_established(Duration::from_secs(3)).await?;
    srv_h.wait_established(Duration::from_secs(3)).await?;

    // Mix corrupted packets matching `sid` (bad tag) with valid datagrams.
    let rogue = QioUdpLink::bind(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 0))?;
    let pool = LocalSlabPool::new(2);
    for seq in 0..4u64 {
      let mut bad = pool.take_for(64).expect("slab");
      bad.prepare_len(32);
      let n = key.seal_into(true, 10_000 + seq, b"forged-bytes", bad.as_mut_slice())?;
      bad.truncate(n);
      bad.as_mut_slice()[n - 1] ^= 0xFF;
      let _ = AsyncLink::<SlabPage>::send_to(&rogue, &srv_addr, bad).await;
    }

    cli
      .send_datagram(Bytes::from_static(b"still-alive"))
      .await?;
    let got = srv_h.recv_datagram().await.expect("valid dgram");
    assert_eq!(got.as_ref(), b"still-alive");

    // Drop server shard handle without calling close(): Drop wakes dirty_q reactor immediately.
    drop(srv_h);
    let start = Instant::now();
    while mux.session_cnt() > 0 && start.elapsed() < Duration::from_secs(2) {
      sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(mux.session_cnt(), 0, "dropped MuxSessionHandle lingered");
    drop(cli);
    OK
  })
}

#[test]
fn mux_multi_session_scaling_1_16_64_256() -> Result<()> {
  Runtime::new()?.block_on(async {
    let lo: SocketAddr = "127.0.0.1:0".parse()?;
    let cfg = MpConfig {
      path_max: 1,
      ..Default::default()
    };
    for session_cnt in [1usize, 16, 64, 256] {
      let udp_srv = QioUdpLink::bind(lo)?;
      let srv_addr = *udp_srv.local();
      let mux = QioMpMux::new(vec![udp_srv], Vec::new())?;

      let mut seen_port = HashSet::with_capacity(session_cnt);
      let mut srv_li = Vec::with_capacity(session_cnt);
      let mut cli_li = Vec::with_capacity(session_cnt);
      let start = Instant::now();
      for idx in 0..session_cnt {
        let mut uuid = [0u8; 16];
        uuid[..8].copy_from_slice(&(idx as u64).to_le_bytes());
        uuid[8..12].copy_from_slice(&(session_cnt as u32).to_le_bytes());
        let key = ObfsKey::from_uuid(uuid);
        srv_li.push(mux.register(key, cfg.clone())?);
        let cli_udp = QioUdpLink::bind(lo)?;
        let cli_port = cli_udp.local().to_socket_addr()?.port();
        assert!(
          seen_port.insert(cli_port),
          "ephemeral UDP port collision at M={session_cnt} idx={idx} port={cli_port}"
        );
        let obfs = ObfsLink::new(QioLink::Udp(cli_udp), key, true);
        cli_li.push(QioMpConn::connect(vec![obfs], vec![srv_addr], cfg.clone())?);
      }

      for (idx, cli) in cli_li.iter().enumerate() {
        if let Err(err) = cli.wait_established(Duration::from_secs(5)).await {
          eprintln!(
            "MUX M={session_cnt} idx={idx} cli={:?} srv={:?} mux_cnt={}",
            cli.stats(),
            srv_li[idx].stats(),
            mux.session_cnt(),
          );
          return Err(err.into());
        }
        srv_li[idx].wait_established(Duration::from_secs(5)).await?;
      }
      for (idx, cli) in cli_li.iter().enumerate() {
        let tag = Bytes::from(format!("m={session_cnt}-i={idx}"));
        cli.send_datagram(tag.clone()).await?;
        let got = srv_li[idx].recv_datagram().await.expect("mux dgram");
        assert_eq!(got, tag);
      }
      let elapsed = start.elapsed();
      eprintln!("QioMpMux M={session_cnt}: {elapsed:?}");

      for cli in cli_li {
        let _ = cli.close().await;
      }
      for srv in srv_li {
        let _ = srv.close().await;
      }
      let dl = Instant::now() + Duration::from_secs(2);
      while mux.session_cnt() > 0 && Instant::now() < dl {
        sleep(Duration::from_millis(5)).await;
      }
      assert_eq!(mux.session_cnt(), 0);
      drop(mux);
      for _ in 0..4 {
        yield_now().await;
      }
    }
    OK
  })
}

#[test]
fn udp_bind_reuse_port_smoke() -> Result<()> {
  Runtime::new()?.block_on(async {
    let a = QioUdpLink::bind_reuse_port("127.0.0.1:0".parse()?, LinkId(0))?;
    let sa = a.local().to_socket_addr().map_err(|_| Error::NoPath)?;
    let b = QioUdpLink::bind_reuse_port(sa, LinkId(1))?;
    assert_eq!(b.local().to_socket_addr().map_err(|_| Error::NoPath)?, sa);
    OK
  })
}

#[test]
fn mux_drops_replayed_and_reflected_punch_probes() -> Result<()> {
  Runtime::new()?.block_on(async {
    let udp_srv = QioUdpLink::bind("127.0.0.1:0".parse()?)?;
    let srv_addr = *udp_srv.local();
    let mux = QioMpMux::new(vec![udp_srv], Vec::new())?;
    let key = ObfsKey::from_uuid([0x5A; 16]);
    let _srv = mux.register(key, MpConfig::default())?;
    let rogue = QioUdpLink::bind("127.0.0.1:0".parse()?)?;
    let sid = key.session_id();

    let mut probe = [0u8; OBFS_HDR_LEN + PUNCH_PKT_LEN];
    PunchPacket::ping(sid, 7, 1)
      .encode_to(&mut probe[OBFS_HDR_LEN..])
      .map_err(|_| Error::Frame)?;
    let probe_len = key
      .seal_in_place(true, 1, &mut probe, PUNCH_PKT_LEN)
      .map_err(|_| Error::Frame)?;
    assert!(matches!(
      AsyncLink::<SlabPage>::try_send_to(&rogue, &srv_addr, &probe[..probe_len]),
      Some(Ok(_))
    ));

    let pool = LocalSlabPool::new(2);
    let page = pool.take_for(64).ok_or(Error::NoPath)?;
    let (res, page) = timeout(Duration::from_secs(2), rogue.recv_from(page))
      .await
      .expect("punch pong timed out");
    let (pong_len, _) = res?;
    assert_eq!(pong_len, OBFS_HDR_LEN + PUNCH_PKT_LEN);
    pool.put(page);

    // Replaying the exact wire bytes must not produce a second pong.
    assert!(matches!(
      AsyncLink::<SlabPage>::try_send_to(&rogue, &srv_addr, &probe[..probe_len]),
      Some(Ok(_))
    ));
    let replay_page = pool.take_for(64).ok_or(Error::NoPath)?;
    assert!(
      timeout(Duration::from_millis(300), rogue.recv_from(replay_page))
        .await
        .is_err(),
      "replayed punch probe was accepted"
    );

    // A server-direction seal is a reflection of our own reply and must be dropped too.
    let mut reflected = [0u8; OBFS_HDR_LEN + PUNCH_PKT_LEN];
    PunchPacket::ping(sid, 7, 2)
      .encode_to(&mut reflected[OBFS_HDR_LEN..])
      .map_err(|_| Error::Frame)?;
    let reflected_len = key
      .seal_in_place(false, 2, &mut reflected, PUNCH_PKT_LEN)
      .map_err(|_| Error::Frame)?;
    assert!(matches!(
      AsyncLink::<SlabPage>::try_send_to(&rogue, &srv_addr, &reflected[..reflected_len]),
      Some(Ok(_))
    ));
    let reflect_page = pool.take_for(64).ok_or(Error::NoPath)?;
    assert!(
      timeout(Duration::from_millis(300), rogue.recv_from(reflect_page))
        .await
        .is_err(),
      "server-direction probe was reflected"
    );
    OK
  })
}
