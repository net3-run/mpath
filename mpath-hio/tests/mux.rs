use std::{
  collections::BTreeMap,
  net::{Ipv4Addr, SocketAddr},
  time::{Duration, Instant},
};

use aok::{OK, Result};
use bytes::Bytes;
use ctor::ctor;
use hio::{
  Runtime,
  time::{sleep, timeout},
  yield_now,
};
use ihash::{HashSet, HashSetExt};
use mpath_core::{Error, MpConfig, Role, StreamClass};
use mpath_hio::{
  HioLink, HioMpConn, HioMpMux, HioUdpLink, LocalSlabPool, MuxTimerWheel, SlabPage, TcpLink,
  TcpListener, dial_mux_tcp, mux_driver_cfg, mux_runtime_builder,
};
use mpath_link::{AsyncLink, LinkAddr, LinkId};
use mpath_obfs::{OBFS_HDR_LEN, ObfsKey, ObfsLink};
use mpath_punch::{PUNCH_PKT_LEN, PunchPacket};

#[ctor(unsafe)]
fn init() {
  log_init::init();
}

#[test]
fn mux_multi_session_shared_port_roaming_and_tcp_fallback() -> Result<()> {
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
      let udp = HioUdpLink::bind(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 0))?;
      let obfs = ObfsLink::new(HioLink::Udp(udp), *key, true);
      let conn = HioMpConn::connect(vec![obfs], vec![srv_udp_addr], MpConfig::default())?;
      conn.wait_established(Duration::from_secs(3)).await?;
      srv_h_li[idx]
        .wait_established(Duration::from_secs(3))
        .await?;
      cli_li.push(conn);
    }

    // Wrong UUID packets must be dropped silently without stalling valid sessions.
    let rogue_udp = HioUdpLink::bind(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 0))?;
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
    let new_udp = HioUdpLink::bind(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 0))?;
    let new_obfs = ObfsLink::new(HioLink::Udp(new_udp), key_li[0], true);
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
    let tcp_hio = ObfsLink::new(HioLink::Tcp(tcp_obfs.into_inner()), key_li[1], true);
    cli_li[1].add_punched_path(mpath_punch::PunchedPath {
      link: tcp_hio,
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
    let udp_srv = HioUdpLink::bind(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 0))?;
    let srv_addr = *udp_srv.local();
    let mux = HioMpMux::new(vec![udp_srv], Vec::new())?;
    let key = ObfsKey::from_uuid([0xAA; 16]);
    let srv_h = mux.register(key, MpConfig::default())?;
    let cli = HioMpConn::connect(
      vec![ObfsLink::new(
        HioLink::Udp(HioUdpLink::bind(SocketAddr::new(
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
    let rogue = HioUdpLink::bind(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 0))?;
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
      let udp_srv = HioUdpLink::bind(lo)?;
      let srv_addr = *udp_srv.local();
      let mux = HioMpMux::new(vec![udp_srv], Vec::new())?;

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
        let cli_udp = HioUdpLink::bind(lo)?;
        let cli_port = cli_udp.local().to_socket_addr()?.port();
        assert!(
          seen_port.insert(cli_port),
          "ephemeral UDP port collision at M={session_cnt} idx={idx} port={cli_port}"
        );
        let obfs = ObfsLink::new(HioLink::Udp(cli_udp), key, true);
        cli_li.push(HioMpConn::connect(vec![obfs], vec![srv_addr], cfg.clone())?);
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
      eprintln!("HioMpMux M={session_cnt}: {elapsed:?}");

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
    let a = HioUdpLink::bind_reuse_port("127.0.0.1:0".parse()?, LinkId(0))?;
    let sa = a.local().to_socket_addr().map_err(|_| Error::NoPath)?;
    let b = HioUdpLink::bind_reuse_port(sa, LinkId(1))?;
    assert_eq!(b.local().to_socket_addr().map_err(|_| Error::NoPath)?, sa);
    OK
  })
}

#[test]
fn mux_drops_replayed_and_reflected_punch_probes() -> Result<()> {
  Runtime::new()?.block_on(async {
    let udp_srv = HioUdpLink::bind("127.0.0.1:0".parse()?)?;
    let srv_addr = *udp_srv.local();
    let mux = HioMpMux::new(vec![udp_srv], Vec::new())?;
    let key = ObfsKey::from_uuid([0x5A; 16]);
    let _srv = mux.register(key, MpConfig::default())?;
    let rogue = HioUdpLink::bind("127.0.0.1:0".parse()?)?;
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
    drop(page);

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

fn next_rng(state: &mut u64) -> u64 {
  *state ^= *state << 13;
  *state ^= *state >> 7;
  *state ^= *state << 17;
  *state
}

#[test]
fn mux_timer_wheel_matches_oracle_and_scales_to_10k() -> Result<()> {
  let base = Instant::now();
  let mut now = base;
  let mut wheel = MuxTimerWheel::new(base);
  let slot_cnt = 128u64;
  let mut slot_li: Vec<Option<u32>> = (0..slot_cnt)
    .map(|sid| Some(wheel.alloc_slot(sid)))
    .collect();
  let mut oracle: BTreeMap<u64, Instant> = BTreeMap::new();
  let mut expired = Vec::new();
  let mut rng = 0x517C_C1B7_2722_0A95u64;

  for step in 0..2_000u64 {
    let op = next_rng(&mut rng) % 10;
    let sid = next_rng(&mut rng) % slot_cnt;
    if op < 5 {
      // Mix sub-125us, multi-level, and beyond-WHEEL_SPAN deadlines.
      let delay_us = match op {
        0 => 10 + (next_rng(&mut rng) % 110),
        1 => 125 + (next_rng(&mut rng) % 25_000),
        2 => 25_000 + (next_rng(&mut rng) % 5_000_000),
        _ => 2_200_000_000,
      };
      let slot = *slot_li[sid as usize].get_or_insert_with(|| wheel.alloc_slot(sid));
      let at = now + Duration::from_micros(delay_us);
      wheel.upsert(slot, Some(at), now);
      oracle.insert(sid, at);
    } else if op == 5 {
      if let Some(slot) = slot_li[sid as usize] {
        wheel.upsert(slot, None, now);
      }
      oracle.remove(&sid);
    } else if op == 6 {
      if let Some(slot) = slot_li[sid as usize].take() {
        wheel.free_slot(slot);
      }
      oracle.remove(&sid);
    } else {
      let advance_us = if step % 97 == 0 {
        // Jump beyond one full 4-level wheel span (> 2097 s) in one step.
        2_500_000_000
      } else if step % 3 == 0 {
        50 + (next_rng(&mut rng) % 900)
      } else {
        1_000 + (next_rng(&mut rng) % 40_000)
      };
      now += Duration::from_micros(advance_us);
      wheel.pop_expired(now, &mut expired);
      let actual_set: HashSet<u64> = expired.iter().copied().collect();
      assert_eq!(actual_set.len(), expired.len(), "duplicate expiry returned");

      let mut expected_set = HashSet::new();
      oracle.retain(|&key_sid, &mut dl| {
        if dl <= now {
          expected_set.insert(key_sid);
          false
        } else {
          true
        }
      });
      assert_eq!(actual_set, expected_set, "expiry mismatch at step {step}");
    }

    if let Some(&oracle_min) = oracle.values().min() {
      let wheel_dl = wheel.next_deadline().expect("wheel missing armed deadline");
      assert!(
        wheel_dl <= oracle_min,
        "wheel deadline {wheel_dl:?} overshot oracle min {oracle_min:?}"
      );
    } else {
      assert!(
        wheel.next_deadline().is_none(),
        "empty oracle still had wheel deadline"
      );
    }
  }

  // Drain any remaining future items via repeated jumps to `next_deadline()`.
  while let Some(dl) = wheel.next_deadline() {
    now = now.max(dl);
    wheel.pop_expired(now, &mut expired);
    for sid in &expired {
      let removed = oracle.remove(sid);
      assert!(removed.is_some(), "unexpected residual sid {sid}");
    }
  }
  assert!(
    oracle.is_empty(),
    "oracle retained unfired deadlines: {oracle:?}"
  );

  // 10k-session dense tick and sub-ms deadline test.
  let mut large = MuxTimerWheel::new(base);
  let large_slot_li: Vec<u32> = (0..10_000u64).map(|sid| large.alloc_slot(sid)).collect();
  for (idx, &slot) in large_slot_li.iter().enumerate() {
    let delay = Duration::from_micros(80 + ((idx as u64 * 17) % 10_000));
    large.upsert(slot, Some(base + delay), base);
  }
  large.pop_expired(base + Duration::from_millis(20), &mut expired);
  assert_eq!(expired.len(), 10_000);
  assert!(large.next_deadline().is_none());
  OK
}

#[test]
fn mux_driver_cfg_and_runtime_builder_defaults() -> Result<()> {
  let cfg = mux_driver_cfg();
  assert_eq!(cfg.sq_cap, 1024);
  assert_eq!(cfg.fixed_fd_cap, 1024);
  let rt = mux_runtime_builder().build()?;
  drop(rt);
  OK
}

/// Refusing TCP attaches (both inbound `dial_mux_tcp` handshakes and direct
/// `attach_tcp_link`) must leave the existing UDP path usable and must not
/// corrupt the path table.
#[test]
fn mux_tcp_attach_at_path_capacity_preserves_udp_path() -> Result<()> {
  Runtime::new()?.block_on(async {
    let udp_srv = HioUdpLink::bind(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 0))?;
    let srv_udp_addr = *udp_srv.local();
    let mux_tcp = TcpListener::bind(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 0)).await?;
    let mux_tcp_addr = mux_tcp
      .local_addr()
      .to_socket_addr()
      .map_err(|_| Error::NoPath)?;
    let tcp_srv = TcpListener::bind(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 0)).await?;
    let tcp_addr = tcp_srv
      .local_addr()
      .to_socket_addr()
      .map_err(|_| Error::NoPath)?;
    let key = ObfsKey::from_uuid([0x5B; 16]);
    let cfg = MpConfig {
      path_max: 1,
      ..MpConfig::default()
    };
    let mux = HioMpMux::new(vec![udp_srv], vec![mux_tcp])?;
    let srv_h = mux.register(key, cfg.clone())?;

    let udp = HioUdpLink::bind(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 0))?;
    let obfs = ObfsLink::new(HioLink::Udp(udp), key, true);
    let cli = HioMpConn::connect(vec![obfs], vec![srv_udp_addr], cfg)?;
    cli.wait_established(Duration::from_secs(3)).await?;
    srv_h.wait_established(Duration::from_secs(3)).await?;

    // Exercise the real inbound `handle_mux_tcp_conn` -> `try_reserve_tcp_slot` path at capacity.
    assert!(
      dial_mux_tcp(mux_tcp_addr, key, Duration::from_secs(1))
        .await
        .is_err(),
      "inbound dial_mux_tcp at path_max must refuse without ACK"
    );

    let dial = TcpLink::connect(tcp_addr, LinkId(1));
    let accept = tcp_srv.accept(LinkId(2));
    let (dial, accept) = (dial.await?, accept.await?);
    assert!(
      mux.attach_tcp_link(srv_h.session_id(), accept).is_err(),
      "path table at path_max must refuse a new TCP path"
    );

    // Neither rejected attach disturbed the active UDP path or entry state.
    cli.send_datagram(Bytes::from_static(b"still-udp")).await?;
    let got = timeout(Duration::from_secs(2), srv_h.recv_datagram()).await;
    assert_eq!(got?, Some(Bytes::from_static(b"still-udp")));
    drop(dial);

    // Wait until server teardown removes the session entry, then verify attaching
    // to the retired session id is rejected instead of resurrecting a dead entry.
    cli.close().await?;
    srv_h.close().await?;
    let closed = timeout(Duration::from_secs(2), async {
      while srv_h.recv_datagram().await.is_some() {}
    })
    .await;
    assert!(closed.is_ok(), "mux server session did not close in time");
    assert!(!mux.unregister(srv_h.session_id()));
    let dial = TcpLink::connect(tcp_addr, LinkId(3));
    let accept = tcp_srv.accept(LinkId(4));
    let (dial, accept) = (dial.await?, accept.await?);
    assert!(mux.attach_tcp_link(srv_h.session_id(), accept).is_err());
    drop(dial);
    OK
  })
}

#[test]
fn mux_attach_udp_link_and_drop_mux_teardown() -> Result<()> {
  Runtime::new()?.block_on(async {
    let lo: SocketAddr = "127.0.0.1:0".parse()?;
    let shared_udp = HioUdpLink::bind(lo)?;
    let mux = HioMpMux::new(vec![shared_udp], Vec::new())?;

    let key = ObfsKey::from_uuid([0x6C; 16]);
    let srv_h = mux.register(key, MpConfig::default())?;

    let srv_punched = HioUdpLink::bind(lo)?;
    let cli_punched = HioUdpLink::bind(lo)?;
    let srv_punched_addr = *srv_punched.local();
    let cli_punched_addr = *cli_punched.local();

    let pid = mux.attach_udp_link(srv_h.session_id(), srv_punched, cli_punched_addr)?;
    assert_eq!(pid, 0);

    let cli = HioMpConn::connect(
      vec![ObfsLink::new(HioLink::Udp(cli_punched), key, true)],
      vec![srv_punched_addr],
      MpConfig::default(),
    )?;
    cli.wait_established(Duration::from_secs(3)).await?;
    srv_h.wait_established(Duration::from_secs(3)).await?;

    cli
      .send_datagram(Bytes::from_static(b"attached-udp-dgram"))
      .await?;
    let got = timeout(Duration::from_secs(2), srv_h.recv_datagram()).await?;
    assert_eq!(got, Some(Bytes::from_static(b"attached-udp-dgram")));

    let st = cli.open_stream(StreamClass::Highspeed, true).await?;
    cli
      .send(st, Bytes::from_static(b"attached-udp-stream"), true)
      .await?;
    let chunk = timeout(Duration::from_secs(2), srv_h.recv())
      .await?
      .expect("attached udp stream chunk");
    assert_eq!(chunk.data, Bytes::from_static(b"attached-udp-stream"));
    assert!(chunk.fin);

    // Out-of-bounds timer slot operations must be ignored safely.
    let mut wheel = MuxTimerWheel::new(Instant::now());
    wheel.upsert(999, Some(Instant::now()), Instant::now());
    wheel.free_slot(999);
    assert!(wheel.next_deadline().is_none());

    // Dropping the mux must clean up and close pending sessions immediately.
    let pending_key = ObfsKey::from_uuid([0x6D; 16]);
    let pending_h = mux.register(pending_key, MpConfig::default())?;
    drop(mux);
    let closed = timeout(Duration::from_secs(1), async {
      while srv_h.recv_datagram().await.is_some() {}
    })
    .await;
    assert!(closed.is_ok(), "mux drop did not close active session");
    assert!(
      pending_h
        .wait_established(Duration::from_secs(1))
        .await
        .is_err()
    );
    drop(cli);
    OK
  })
}
