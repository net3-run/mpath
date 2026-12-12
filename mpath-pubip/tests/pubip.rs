use std::{
  cell::Cell,
  future::poll_fn,
  io::Result as IoResult,
  net::{IpAddr, Ipv4Addr, SocketAddr},
  pin::pin,
  rc::Rc,
  task::Poll,
  time::{Duration, Instant},
};
#[cfg(feature = "dht")]
use std::{fmt::Write, net::Ipv6Addr};

use aok::{OK, Void};
use hio::{
  Runtime,
  buf::{LocalBuf, LocalBufMut, ReadRentExt, WriteRentExt},
  current_driver,
  net::NetCore,
  spawn_local,
  sync::AbortSource,
  tcp::TcpListener as HioTcpListener,
  time::{sleep, timeout},
  udp::UdpSock,
};
use mpath_link::{is_public_ipv4, is_public_ipv6};
use mpath_nat::{NatType, StunReq, StunResp};
use mpath_pubip::{
  ConsensusTally, Error as PubIpError, HedgedCfg, LocalNetInfo, MockNetChangeSource,
  NetChangeEvent, NetChangeKind, ProbeVote, PubIpCfg, PubIpService, QuorumStatus, SourceHealth,
  clear_default, current, install_default, is_cn_ipv6, is_overlay_iface, is_overlay_ipv4,
  is_overlay_ipv6, is_virtual_iface, order_health_li, race_for_quorum, reflect_tcp_socket,
  replica_channel, scan_local_iface_li,
};
#[cfg(feature = "dht")]
use mpath_pubip::{
  decode_bencode, decode_find_node_resp, decode_tracker_peer_li, encode_bt_handshake,
  encode_find_node, parse_bt_port_from_stream, parse_torrent_meta, sha1_digest,
};

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

#[test]
fn public_ip_and_iface_filtering() -> Void {
  assert!(!is_public_ipv4("100.64.1.1".parse()?));
  assert!(!is_public_ipv4("100.112.231.71".parse()?));
  assert!(!is_public_ipv4("198.18.0.1".parse()?));
  assert!(!is_public_ipv4("192.168.1.1".parse()?));
  assert!(!is_public_ipv4("10.0.0.1".parse()?));
  assert!(!is_public_ipv4("127.0.0.1".parse()?));
  assert!(is_public_ipv4("66.94.126.189".parse()?));
  assert!(is_public_ipv4("113.80.29.254".parse()?));

  assert!(!is_public_ipv6("fd7a:115c:a1e0::bc3b:835d".parse()?));
  assert!(!is_public_ipv6("fdfe:dcba:9876::1".parse()?));
  assert!(!is_public_ipv6("fe80::1".parse()?));
  assert!(!is_public_ipv6("2001::1f0d:4b05".parse()?));
  assert!(!is_public_ipv6("2001:db8::1".parse()?));
  assert!(is_public_ipv6("2605:a141:2288:4651::1".parse()?));
  assert!(is_public_ipv6(
    "240e:3bc:301f:6e50:8e17:dd2a:d744:dd86".parse()?
  ));

  assert!(is_cn_ipv6("240e:3bc:301f:6e50::1".parse()?));
  assert!(is_cn_ipv6("2409:8a55::1".parse()?));
  assert!(is_cn_ipv6("2408:8214::1".parse()?));
  assert!(!is_cn_ipv6("2605:a141:2288:4651::1".parse()?));

  assert!(is_virtual_iface("tailscale0"));
  assert!(is_virtual_iface("utun"));
  assert!(is_virtual_iface("docker0"));
  assert!(is_virtual_iface("br-0c78d610d10d"));
  assert!(is_virtual_iface("veth7cea579"));
  assert!(!is_virtual_iface("eth0"));
  assert!(!is_virtual_iface("wlp195s0"));
  assert!(!is_virtual_iface("en0"));

  let info = scan_local_iface_li();
  for ip in &info.public_v4_li {
    assert!(is_public_ipv4(*ip));
  }
  for ip in &info.public_v6_li {
    assert!(is_public_ipv6(*ip));
  }
  OK
}

#[test]
fn overlay_iface_and_addr_classification() -> Void {
  for name in [
    "tailscale0",
    "Tailscale0",
    "TS0",
    "wg0",
    "utun3",
    "tun0",
    "zt0",
    "zerotier-one",
    "nebula1",
    "easytier0",
  ] {
    assert!(is_overlay_iface(name), "expected overlay: {name}");
  }
  for name in [
    "lo",
    "lo0",
    "docker0",
    "br-0c78d610d10d",
    "veth7cea579",
    "virbr0",
    "cni0",
    "flannel.1",
    "podman0",
    "kube-ipvs0",
    "clash0",
    "mihomo",
    "meta",
    "sing-box",
    "eth0",
    "wlp195s0",
    "en0",
  ] {
    assert!(!is_overlay_iface(name), "expected non-overlay: {name}");
  }

  for ip in [
    "100.64.1.1",
    "100.100.100.100",
    "10.0.0.1",
    "172.16.5.4",
    "192.168.1.10",
  ] {
    assert!(is_overlay_ipv4(ip.parse()?), "expected overlay v4: {ip}");
  }
  for ip in [
    "198.18.0.1",
    "198.19.255.254",
    "127.0.0.1",
    "169.254.1.1",
    "224.0.0.1",
    "255.255.255.255",
    "0.0.0.0",
    "8.8.8.8",
    "1.1.1.1",
  ] {
    assert!(!is_overlay_ipv4(ip.parse()?), "expected rejected v4: {ip}");
  }

  for ip in ["fd7a:115c:a1e0::1", "fd00::1", "fc00::abcd"] {
    assert!(is_overlay_ipv6(ip.parse()?), "expected overlay v6: {ip}");
  }
  for ip in ["fe80::1", "::1", "::", "ff02::1", "2606:4700:4700::1111"] {
    assert!(!is_overlay_ipv6(ip.parse()?), "expected rejected v6: {ip}");
  }
  OK
}

#[test]
fn local_net_info_keeps_overlay_addresses_separate() -> Void {
  let info = scan_local_iface_li();
  for ip in &info.overlay_v4_li {
    assert!(is_overlay_ipv4(*ip), "bad overlay v4: {ip}");
    assert!(
      !info.public_v4_li.contains(ip),
      "overlay leaked to WAN: {ip}"
    );
    assert!(!info.lan_v4_li.contains(ip), "overlay leaked to LAN: {ip}");
  }
  for ip in &info.overlay_v6_li {
    assert!(is_overlay_ipv6(*ip), "bad overlay v6: {ip}");
    assert!(
      !info.public_v6_li.contains(ip),
      "overlay leaked to WAN: {ip}"
    );
  }
  for ip in &info.public_v4_li {
    assert!(is_public_ipv4(*ip), "bad public v4: {ip}");
  }
  for ip in &info.public_v6_li {
    assert!(is_public_ipv6(*ip), "bad public v6: {ip}");
  }

  let empty = LocalNetInfo::default();
  assert!(empty.overlay_v4_li.is_empty());
  assert!(empty.overlay_v6_li.is_empty());
  Ok(())
}

#[test]
fn consensus_tally_prevents_single_group_spoofing() -> Void {
  let mut tally = ConsensusTally::new(2, 3);
  let real_ip: IpAddr = "66.94.126.189".parse()?;
  let spoof_ip: IpAddr = "1.2.3.4".parse()?;

  assert_eq!(tally.record(spoof_ip, 10, 1), QuorumStatus::Pending);
  // Same group voting twice cannot amplify weight.
  assert_eq!(tally.record(spoof_ip, 10, 5), QuorumStatus::Pending);

  assert_eq!(tally.record(real_ip, 101, 2), QuorumStatus::Pending);
  assert_eq!(
    tally.record(real_ip, 102, 1),
    QuorumStatus::Confirmed(real_ip)
  );
  assert_eq!(tally.best(), Some((real_ip, true)));

  // Once confirmed, later votes for another IP remain monotonic.
  assert_eq!(
    tally.record(spoof_ip, 201, 5),
    QuorumStatus::Confirmed(real_ip)
  );
  assert_eq!(
    tally.record(spoof_ip, 202, 5),
    QuorumStatus::Confirmed(real_ip)
  );
  assert_eq!(tally.best(), Some((real_ip, true)));
  OK
}

#[test]
fn wait_ready_and_reflect_saturate_duration_max_without_panic() -> Void {
  Runtime::new()?.block_on(async {
    let listener = HioTcpListener::bind(
      NetCore::new(current_driver()),
      "127.0.0.1:0".parse::<SocketAddr>()?,
    )?;
    let srv_sa = listener.local_addr()?;
    let mapped: SocketAddr = "66.94.126.189:40009".parse()?;
    spawn_local(async move {
      let Ok((mut stream, _peer)) = listener.accept().await else {
        return;
      };
      let (res, hdr) = stream.read_exact(vec![0u8; 20]).await;
      if res.is_err() {
        return;
      }
      let body_len = usize::from(u16::from_be_bytes([hdr[2], hdr[3]]));
      let (res, body) = stream.read_exact(vec![0u8; body_len]).await;
      if res.is_err() {
        return;
      }
      let mut req_raw = hdr.to_vec();
      req_raw.extend_from_slice(&body);
      let Ok(req) = StunReq::decode_from(&req_raw) else {
        return;
      };
      let resp = StunResp {
        tx_id: req.tx_id,
        mapped: Some(mapped),
        other: None,
        add_fingerprint: false,
      };
      let mut raw = [0u8; 128];
      if let Ok(len) = resp.encode_to(&mut raw) {
        let _ = stream.write_all(raw[..len].to_vec()).await;
      }
    })
    .detach();

    let (_actual, got) =
      reflect_tcp_socket("127.0.0.1:0".parse()?, &[srv_sa], Duration::MAX).await?;
    assert_eq!(got, mapped);

    let svc = PubIpService::new(PubIpCfg {
      probe_timeout: Duration::from_millis(80),
      enable_doh: false,
      enable_dht: false,
      enable_mirror_cold_start: false,
      enable_nat_classify: false,
      stun_v4_li: vec![srv_sa],
      stun_v6_li: Vec::new(),
      raced_cfg: HedgedCfg {
        attempt_timeout: Duration::from_millis(40),
        total_timeout: Duration::from_millis(80),
        ..HedgedCfg::default()
      },
      ..PubIpCfg::default()
    });
    let snap = svc.probe_once().await;
    assert!(snap.version > 0);
    assert_eq!(svc.wait_ready(Duration::MAX).await?.version, snap.version);
    OK
  })
}

#[cfg(feature = "dht")]
#[test]
fn bencode_bt_dht_and_tracker_roundtrip() -> Void {
  assert_eq!(
    hex_str(&sha1_digest(b"abc")),
    "a9993e364706816aba3e25717850c26c9cd0d89d"
  );

  // Encode & decode BEP 32 find_node query.
  let mut req_buf = [0u8; 128];
  let node_id = [0x11u8; 20];
  let target_id = [0x22u8; 20];
  let len = encode_find_node(&mut req_buf, *b"aa", &node_id, &target_id);
  let (decoded_q, used) = decode_bencode(&req_buf[..len])?;
  assert_eq!(used, len);
  assert!(decoded_q.dict_get(b"q").is_some());

  // Decode BEP 42 IPv6 response with external IP + nodes6.
  let ext_v6: Ipv6Addr = "2605:a141:2288:4651::1".parse()?;
  let peer_v6: Ipv6Addr = "240e:94c:1::2".parse()?;
  let mut resp = b"d2:ip18:".to_vec();
  resp.extend_from_slice(&ext_v6.octets());
  resp.extend_from_slice(&46812u16.to_be_bytes());
  resp.extend_from_slice(b"1:rd2:id20:");
  resp.extend_from_slice(&[0x33u8; 20]);
  resp.extend_from_slice(b"6:nodes638:");
  resp.extend_from_slice(&[0x44u8; 20]);
  resp.extend_from_slice(&peer_v6.octets());
  resp.extend_from_slice(&6881u16.to_be_bytes());
  resp.extend_from_slice(b"e1:t2:aa1:y1:re");

  let parsed = decode_find_node_resp(&resp, *b"aa")?;
  assert_eq!(
    parsed.reflected_ip,
    Some(SocketAddr::new(IpAddr::V6(ext_v6), 46812))
  );
  assert_eq!(
    parsed.node6_li,
    vec![SocketAddr::new(IpAddr::V6(peer_v6), 6881)]
  );

  // Decode dict-list tracker response (as returned by ipv6.torrent.ubuntu.com).
  let tr = b"d5:peersld2:ip20:240e:3bc:1::2:unuseded2:ip21:240e:3bc:301f:6e50::14:porti51413eeee";
  let tr_peer_li = decode_tracker_peer_li(tr)?;
  assert_eq!(
    tr_peer_li,
    vec![SocketAddr::new("240e:3bc:301f:6e50::1".parse()?, 51413)]
  );

  // Parse synthetic torrent info_hash + BT PORT wire message (id 9).
  let ih = sha1_digest(b"d4:name4:teste");
  let tor = b"d8:announce27:https://tracker.example/ann4:infod4:name4:testee";
  let meta = parse_torrent_meta(tor)?;
  assert_eq!(meta.info_hash, ih);
  assert_eq!(meta.tracker_li, vec!["https://tracker.example/ann"]);

  let hs = encode_bt_handshake(&ih, &[0x55u8; 20]);
  let mut wire = hs.to_vec();
  wire.extend_from_slice(&3u32.to_be_bytes());
  wire.push(9);
  wire.extend_from_slice(&51413u16.to_be_bytes());
  let (ok, dht_bit, port) = parse_bt_port_from_stream(&wire);
  assert!(ok && dht_bit);
  assert_eq!(port, Some(51413));
  OK
}

async fn spawn_mock_stun(
  mapped_ip: IpAddr,
  mapped_port: u16,
  delay: Duration,
  stop: Rc<AbortSource>,
) -> IoResult<SocketAddr> {
  let driver = current_driver();
  let sock = UdpSock::bind(
    NetCore::new(driver),
    "127.0.0.1:0".parse::<SocketAddr>().unwrap(),
  )?;
  let addr = sock.local_addr()?;
  spawn_local(async move {
    loop {
      let buf = LocalBufMut::with_cap(512);
      let mut rfut = pin!(sock.recv_from(buf));
      let mut pstop = pin!(stop.aborted());
      let res = poll_fn(|cx| {
        if pstop.as_mut().poll(cx).is_ready() {
          return Poll::Ready(None);
        }
        match rfut.as_mut().poll(cx) {
          Poll::Ready(out) => Poll::Ready(Some(out)),
          Poll::Pending => Poll::Pending,
        }
      })
      .await;
      let Some((Ok((n, src)), buf)) = res else {
        break;
      };
      let Ok(req) = StunReq::decode_from(&buf.as_slice()[..n]) else {
        continue;
      };
      if !delay.is_zero() {
        sleep(delay).await;
      }
      let resp = StunResp {
        tx_id: req.tx_id,
        mapped: Some(SocketAddr::new(mapped_ip, mapped_port)),
        other: None,
        add_fingerprint: false,
      };
      let mut raw = [0u8; 128];
      if let Ok(len) = resp.encode_to(&mut raw) {
        let _ = sock
          .send_to(LocalBuf::copy_from_slice(&raw[..len]), src)
          .await;
      }
    }
  })
  .detach();
  Ok(addr)
}

#[test]
fn tcp_stun_reflection_reads_exact_header_and_body() -> Void {
  Runtime::new()?.block_on(async {
    let listener = HioTcpListener::bind(
      NetCore::new(current_driver()),
      "127.0.0.1:0".parse::<SocketAddr>()?,
    )?;
    let srv_sa = listener.local_addr()?;
    let mapped: SocketAddr = "66.94.126.189:40001".parse()?;
    spawn_local(async move {
      let Ok((mut stream, _peer)) = listener.accept().await else {
        return;
      };
      let (res, hdr) = stream.read_exact(vec![0u8; 20]).await;
      if res.is_err() {
        return;
      }
      let body_len = usize::from(u16::from_be_bytes([hdr[2], hdr[3]]));
      let (res, body) = stream.read_exact(vec![0u8; body_len]).await;
      if res.is_err() {
        return;
      }
      let mut req_raw = hdr.to_vec();
      req_raw.extend_from_slice(&body);
      let Ok(req) = StunReq::decode_from(&req_raw) else {
        return;
      };
      let resp = StunResp {
        tx_id: req.tx_id,
        mapped: Some(mapped),
        other: None,
        add_fingerprint: false,
      };
      let mut raw = [0u8; 128];
      if let Ok(len) = resp.encode_to(&mut raw) {
        let _ = stream.write_all(raw[..len].to_vec()).await;
      }
    })
    .detach();

    let (actual, got) =
      reflect_tcp_socket("127.0.0.1:0".parse()?, &[srv_sa], Duration::from_secs(2)).await?;
    assert_eq!(got, mapped);
    assert_eq!(actual.ip(), IpAddr::V4(Ipv4Addr::LOCALHOST));
    OK
  })
}

#[test]
fn tcp_stun_reflection_rejects_oversized_or_unaligned_frame() -> Void {
  Runtime::new()?.block_on(async {
    let listener = HioTcpListener::bind(
      NetCore::new(current_driver()),
      "127.0.0.1:0".parse::<SocketAddr>()?,
    )?;
    let srv_sa = listener.local_addr()?;
    spawn_local(async move {
      let Ok((mut stream, _peer)) = listener.accept().await else {
        return;
      };
      let (res, _hdr) = stream.read_exact(vec![0u8; 20]).await;
      if res.is_err() {
        return;
      }
      // Send a bogus HTTP-like header whose bytes [2..4] declare a 21584-byte body.
      let _ = stream
        .write_all(LocalBuf::from_static(b"HTTP/1.1 400 Bad Req"))
        .await;
    })
    .detach();

    let err = reflect_tcp_socket("127.0.0.1:0".parse()?, &[srv_sa], Duration::from_secs(2))
      .await
      .unwrap_err();
    assert!(
      matches!(err, PubIpError::Nat(_)),
      "expected StunLen error, got {err:?}"
    );
    OK
  })
}

#[test]
fn race_for_quorum_cancels_inflight_probes_on_drop() -> Void {
  use std::{cell::RefCell, future::pending};

  struct ProbeDropGuard {
    cnt: Rc<Cell<usize>>,
    stop: Rc<AbortSource>,
  }
  impl Drop for ProbeDropGuard {
    fn drop(&mut self) {
      if self.stop.is_aborted() {
        self.cnt.set(self.cnt.get() + 1);
      }
    }
  }

  Runtime::new()?.block_on(async {
    let health_li = RefCell::new(vec![
      SourceHealth::new(101, 1, true),
      SourceHealth::new(102, 1, true),
    ]);
    let tally = RefCell::new(ConsensusTally::new(2, 2));
    let dropped_cnt = Rc::new(Cell::new(0usize));
    let cfg = HedgedCfg {
      wave_size: 2,
      attempt_timeout: Duration::from_secs(5),
      total_timeout: Duration::from_secs(5),
      ..HedgedCfg::default()
    };

    let res = timeout(
      Duration::from_millis(40),
      race_for_quorum(cfg, &health_li, 0, &tally, |_, stop| {
        let cnt = Rc::clone(&dropped_cnt);
        async move {
          let _guard = ProbeDropGuard { cnt, stop };
          pending::<Option<ProbeVote>>().await
        }
      }),
    )
    .await;
    assert!(res.is_err());

    // Yield briefly so the detached tasks observe the AbortOnDrop signal.
    for _ in 0..5 {
      if dropped_cnt.get() == 2 {
        break;
      }
      sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(dropped_cnt.get(), 2);
    OK
  })
}

#[test]
fn order_health_li_partitions_ready_before_cooled() -> Void {
  let mut h0 = SourceHealth::new(101, 1, false);
  h0.record_fail(1_000_000);
  let mut h1 = SourceHealth::new(102, 1, true);
  h1.record_ok(10_000);
  let mut h2 = SourceHealth::new(103, 1, false);
  h2.record_ok(20_000);
  let ordered = order_health_li(&[h0, h1, h2], 1_000_000, 0);
  assert_eq!(ordered, vec![1, 2, 0]);
  OK
}

#[test]
fn mock_raced_stun_netmon_debounce_and_global_cache() -> Void {
  Runtime::new()?.block_on(async {
    let stop = Rc::new(AbortSource::new());
    // Use real public IP ranges (203.0.113/198.51.100 are doc ranges filtered by is_public_ipv4!).
    let valid_pub_v4: Ipv4Addr = "66.94.126.189".parse()?;
    let srv1 = spawn_mock_stun(
      IpAddr::V4(valid_pub_v4),
      40001,
      Duration::ZERO,
      Rc::clone(&stop),
    )
    .await?;
    let srv2 = spawn_mock_stun(
      IpAddr::V4(valid_pub_v4),
      40001,
      Duration::from_millis(10),
      Rc::clone(&stop),
    )
    .await?;
    let srv3 = spawn_mock_stun(
      IpAddr::V4("8.8.8.8".parse()?),
      40002,
      Duration::from_millis(800),
      Rc::clone(&stop),
    )
    .await?;

    let mock_net = MockNetChangeSource::new();
    let cfg = PubIpCfg {
      refresh_interval: Duration::from_secs(60),
      debounce_window: Duration::from_millis(80),
      probe_timeout: Duration::from_millis(800),
      enable_doh: false,
      enable_dht: false,
      enable_mirror_cold_start: false,
      enable_nat_classify: true,
      stun_v4_li: vec![srv1, srv2, srv3],
      stun_v6_li: Vec::new(),
      ..PubIpCfg::default()
    };

    let svc = PubIpService::start_with_monitor(cfg, mock_net.clone());
    install_default(svc.clone());
    let snap1 = svc.wait_ready(Duration::from_secs(3)).await?;
    assert_eq!(snap1.v4, Some(valid_pub_v4));
    assert!(snap1.v4_confirmed);
    assert_eq!(snap1.nat_v4, NatType::PortRestricted);
    assert_eq!(current().map(|s| s.v4), Some(Some(valid_pub_v4)));

    // Burst of 5 rapid OS network events should coalesce via debounce into 1 re-probe!
    for idx in 0..5 {
      mock_net.push(NetChangeEvent {
        kind: NetChangeKind::AddrChanged,
        family: None,
        if_index: idx,
      });
    }
    let deadline = tokio_free_deadline(Duration::from_secs(2));
    loop {
      let cur = svc.snapshot();
      if cur.version > snap1.version {
        assert!(cur.version <= snap1.version + 2);
        break;
      }
      assert!(Instant::now() < deadline, "debounced refresh missing");
      sleep(Duration::from_millis(20)).await;
    }

    clear_default();
    stop.abort();
    OK
  })
}

#[test]
fn probe_once_preserves_quorum_ip_when_nat_classify_exceeds_deadline() -> Void {
  Runtime::new()?.block_on(async {
    let stop = Rc::new(AbortSource::new());
    let valid_pub_v4: Ipv4Addr = "66.94.126.189".parse()?;
    let srv1 = spawn_mock_stun(
      IpAddr::V4(valid_pub_v4),
      40001,
      Duration::ZERO,
      Rc::clone(&stop),
    )
    .await?;
    let srv2 = spawn_mock_stun(
      IpAddr::V4(valid_pub_v4),
      40001,
      Duration::ZERO,
      Rc::clone(&stop),
    )
    .await?;

    let svc = PubIpService::new(PubIpCfg {
      probe_timeout: Duration::from_millis(80),
      enable_doh: false,
      enable_dht: false,
      enable_mirror_cold_start: false,
      enable_nat_classify: true,
      stun_v4_li: vec![srv1, srv2],
      stun_v6_li: Vec::new(),
      raced_cfg: HedgedCfg {
        attempt_timeout: Duration::from_millis(1200),
        total_timeout: Duration::from_millis(200),
        ..HedgedCfg::default()
      },
      ..PubIpCfg::default()
    });
    let snap = svc.probe_once().await;
    assert_eq!(snap.v4, Some(valid_pub_v4));
    assert!(snap.v4_confirmed);
    stop.abort();
    OK
  })
}

#[test]
fn trigger_refresh_runs_once_and_replica_skips_unready_snapshot() -> Void {
  Runtime::new()?.block_on(async {
    let stop = Rc::new(AbortSource::new());
    let valid_pub_v4: Ipv4Addr = "66.94.126.189".parse()?;
    let srv1 = spawn_mock_stun(
      IpAddr::V4(valid_pub_v4),
      40001,
      Duration::ZERO,
      Rc::clone(&stop),
    )
    .await?;
    let srv2 = spawn_mock_stun(
      IpAddr::V4(valid_pub_v4),
      40001,
      Duration::ZERO,
      Rc::clone(&stop),
    )
    .await?;

    let mock_net = MockNetChangeSource::new();
    let svc = PubIpService::start_with_monitor(
      PubIpCfg {
        refresh_interval: Duration::from_secs(60),
        missing_family_interval: Duration::from_secs(60),
        probe_timeout: Duration::from_millis(120),
        enable_doh: false,
        enable_dht: false,
        enable_mirror_cold_start: false,
        enable_nat_classify: false,
        stun_v4_li: vec![srv1, srv2],
        stun_v6_li: Vec::new(),
        raced_cfg: HedgedCfg {
          attempt_timeout: Duration::from_millis(80),
          total_timeout: Duration::from_millis(120),
          ..HedgedCfg::default()
        },
        ..PubIpCfg::default()
      },
      mock_net,
    );

    let (tx, mut rx) = replica_channel();
    svc.add_replica_tx(tx);
    assert!(rx.try_recv().is_err());

    let snap1 = svc.wait_ready(Duration::from_secs(2)).await?;
    assert_eq!(snap1.version, 1);
    let rep1 = timeout(Duration::from_millis(200), rx.recv()).await??;
    assert_eq!(rep1.version, 1);

    // Yield once so the daemon parks in wait_next_wake, then trigger a single refresh.
    sleep(Duration::from_millis(20)).await;
    svc.trigger_refresh();
    let rep2 = timeout(Duration::from_millis(500), rx.recv()).await??;
    assert_eq!(rep2.version, snap1.version + 1);

    // Ensure no spurious extra refresh fires from a stale pending_refresh flag.
    sleep(Duration::from_millis(80)).await;
    assert_eq!(svc.snapshot().version, rep2.version);

    svc.stop();
    stop.abort();
    OK
  })
}

#[test]
fn wait_ready_unblocks_immediately_on_stop() -> Void {
  Runtime::new()?.block_on(async {
    let svc = PubIpService::new(PubIpCfg::default());
    let svc_stop = svc.clone();
    spawn_local(async move {
      sleep(Duration::from_millis(20)).await;
      svc_stop.stop();
    })
    .detach();

    let err = timeout(Duration::from_millis(500), svc.wait_ready(Duration::MAX))
      .await?
      .unwrap_err();
    assert!(matches!(err, PubIpError::NoPublicIp));
    OK
  })
}

fn tokio_free_deadline(d: Duration) -> Instant {
  Instant::now() + d
}

#[cfg(feature = "dht")]
fn hex_str(raw: &[u8]) -> String {
  let mut s = String::with_capacity(raw.len() * 2);
  for b in raw {
    let _ = write!(&mut s, "{b:02x}");
  }
  s
}

#[test]
#[ignore = "requires live internet access"]
fn live_dual_stack_discovery() -> Void {
  Runtime::new()?.block_on(async {
    let svc = PubIpService::new(PubIpCfg::default());
    let snap = svc.probe_once().await;
    println!("live PubIpSnapshot: {snap:#?}");
    assert!(snap.online);
    assert!(snap.v4.is_some() || snap.v6.is_some());
    if let Some(v4) = snap.v4 {
      assert!(is_public_ipv4(v4));
    }
    if let Some(v6) = snap.v6 {
      assert!(is_public_ipv6(v6));
    }
    OK
  })
}
