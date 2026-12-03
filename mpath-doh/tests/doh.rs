use std::{
  cell::Cell,
  future::poll_fn,
  io::Result as IoResult,
  net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
  pin::pin,
  rc::Rc,
  task::Poll,
  time::{Duration, Instant},
};

use aok::{OK, Void};
use hio::{
  Runtime,
  buf::{AsyncReadRent, LocalBuf, LocalBufMut, WriteRentExt},
  dns::{
    DnsError, DnsReply, MAX_PKT_LEN, QType, TxtReply, decode_reply, decode_txt_li, encode_query,
  },
  net::NetCore,
  spawn_local,
  sync::AbortSource,
  tcp::{TcpListener, TcpStream},
  time::{sleep, timeout},
};
use mpath_doh::{DohCfg, DohError, DohProvider, DohResolver, DohScheme, is_sane_dns_ip};

const EDNS_OPT_LEN: usize = 11;

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

fn query_to_resp_prefix_with(req_wire: &[u8], flag_lo: u8, an_cnt: u16) -> Vec<u8> {
  let ar_cnt = if req_wire.len() >= 12 {
    u16::from_be_bytes([req_wire[10], req_wire[11]])
  } else {
    0
  };
  let keep_len = if ar_cnt == 1 && req_wire.len() >= 12 + EDNS_OPT_LEN {
    req_wire.len() - EDNS_OPT_LEN
  } else {
    req_wire.len()
  };
  let mut resp = req_wire[..keep_len].to_vec();
  if resp.len() >= 12 {
    resp[2] = 0x81;
    resp[3] = flag_lo;
    resp[6..8].copy_from_slice(&an_cnt.to_be_bytes());
    resp[10..12].fill(0);
  }
  resp
}

/// Converts a query (which may include a trailing EDNS0 OPT additional record)
/// into a response header ready for appending Answer RRs.
fn query_to_resp_prefix(req_wire: &[u8]) -> Vec<u8> {
  query_to_resp_prefix_with(req_wire, 0x80, 1)
}

#[test]
fn wire_query_encode_decode_a_aaaa_txt() -> Void {
  let mut buf = [0u8; MAX_PKT_LEN];
  let n = encode_query(&mut buf, 0, "dht.libtorrent.org.", QType::Aaaa)?;
  assert!(n > 17);
  // Header ID must be 0 per RFC 8484 Section 4.1.
  assert_eq!(&buf[..2], &[0, 0]);

  // Craft an AAAA response for `dht.libtorrent.org` using compression pointer 0xC00C.
  let mut resp = query_to_resp_prefix(&buf[..n]);
  resp.extend_from_slice(&[0xC0, 0x0C]); // compressed name -> offset 12
  resp.extend_from_slice(&28u16.to_be_bytes()); // AAAA
  resp.extend_from_slice(&1u16.to_be_bytes()); // IN
  resp.extend_from_slice(&120u32.to_be_bytes()); // TTL 120s
  resp.extend_from_slice(&16u16.to_be_bytes()); // rdlen 16
  let expected_v6: Ipv6Addr = "2a02:752:0:18::128".parse()?;
  resp.extend_from_slice(&expected_v6.octets());

  let reply: DnsReply = decode_reply(&resp, 0, QType::Aaaa)?;
  assert_eq!(reply.min_ttl, 120);
  assert_eq!(reply.addr_li.as_slice(), &[IpAddr::V6(expected_v6)]);

  // Craft a TXT response.
  let tn = encode_query(&mut buf, 0, "stun.easytier.cn", QType::Txt)?;
  let mut tresp = query_to_resp_prefix(&buf[..tn]);
  tresp.extend_from_slice(&[0xC0, 0x0C]);
  tresp.extend_from_slice(&16u16.to_be_bytes());
  tresp.extend_from_slice(&1u16.to_be_bytes());
  tresp.extend_from_slice(&60u32.to_be_bytes());
  let txt = b"211.159.178.231:8489";
  tresp.extend_from_slice(&(u16::try_from(txt.len() + 1)?).to_be_bytes());
  tresp.push(u8::try_from(txt.len())?);
  tresp.extend_from_slice(txt);

  let treply: TxtReply = decode_txt_li(&tresp, 0)?;
  assert_eq!(treply.txt_li, vec!["211.159.178.231:8489".to_owned()]);
  OK
}

#[test]
fn poison_filter_rejects_sinkholes_and_fake_ips() -> Void {
  assert!(!is_sane_dns_ip(
    "dht.transmissionbt.com",
    "2a03:2880:f136:83:face:b00c:0:25de".parse()?
  ));
  assert!(!is_sane_dns_ip(
    "dht.transmissionbt.com",
    "2001::1f0d:4b05".parse()?
  ));
  assert!(!is_sane_dns_ip(
    "dht.libtorrent.org",
    "31.13.95.17".parse()?
  ));
  assert!(!is_sane_dns_ip("dht.libtorrent.org", "198.18.0.1".parse()?));
  assert!(!is_sane_dns_ip("dht.libtorrent.org", "100.64.1.1".parse()?));
  assert!(!is_sane_dns_ip(
    "dht.libtorrent.org",
    "fd7a:115c:a1e0::1".parse()?
  ));
  assert!(is_sane_dns_ip(
    "dht.libtorrent.org",
    "2a02:752:0:18::128".parse()?
  ));
  assert!(is_sane_dns_ip(
    "dht.libtorrent.org",
    "185.157.221.247".parse()?
  ));
  OK
}

fn build_dns_a_or_aaaa_resp(req_wire: &[u8], ip: IpAddr, ttl: u32) -> Vec<u8> {
  let mut out = query_to_resp_prefix(req_wire);
  out.extend_from_slice(&[0xC0, 0x0C]);
  match ip {
    IpAddr::V4(v4) => {
      out.extend_from_slice(&1u16.to_be_bytes());
      out.extend_from_slice(&1u16.to_be_bytes());
      out.extend_from_slice(&ttl.to_be_bytes());
      out.extend_from_slice(&4u16.to_be_bytes());
      out.extend_from_slice(&v4.octets());
    }
    IpAddr::V6(v6) => {
      out.extend_from_slice(&28u16.to_be_bytes());
      out.extend_from_slice(&1u16.to_be_bytes());
      out.extend_from_slice(&ttl.to_be_bytes());
      out.extend_from_slice(&16u16.to_be_bytes());
      out.extend_from_slice(&v6.octets());
    }
  }
  out
}

fn build_txt_resp(req_wire: &[u8], txt: &[u8], ttl: u32) -> Vec<u8> {
  let mut out = query_to_resp_prefix(req_wire);
  out.extend_from_slice(&[0xC0, 0x0C]);
  out.extend_from_slice(&16u16.to_be_bytes());
  out.extend_from_slice(&1u16.to_be_bytes());
  out.extend_from_slice(&ttl.to_be_bytes());
  out.extend_from_slice(&(u16::try_from(txt.len() + 1).unwrap()).to_be_bytes());
  out.push(u8::try_from(txt.len()).unwrap());
  out.extend_from_slice(txt);
  out
}

#[derive(Clone, Copy)]
enum MockBehavior {
  Answer(IpAddr),
  DelayAndAnswer(Duration, IpAddr),
  TxtAnswer(&'static [u8]),
  EmptyAnswer,
  Truncated,
  NxDomain,
  OversizedContentLength,
  StalledBody(Duration),
  Http500,
}

async fn send_mock_wire_resp(stream: &mut TcpStream, resp_wire: &[u8]) {
  let hdr = format!(
    "HTTP/1.1 200 OK\r\nContent-Type: application/dns-message\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
    resp_wire.len()
  );
  let mut msg = hdr.into_bytes();
  msg.extend_from_slice(resp_wire);
  let _ = stream.write_all(LocalBuf::copy_from_slice(&msg)).await;
}

async fn send_mock_dns_resp(stream: &mut TcpStream, req_wire: &[u8], ip: IpAddr) {
  let resp_wire = build_dns_a_or_aaaa_resp(req_wire, ip, 60);
  send_mock_wire_resp(stream, &resp_wire).await;
}

fn mk_mock_prov(label: &str, addr: SocketAddr, is_cn: bool, gid: u16) -> DohProvider {
  DohProvider {
    label: label.to_owned(),
    scheme: DohScheme::Http,
    sni: "doh.local".to_owned(),
    path: "/dns-query".to_owned(),
    port: addr.port(),
    ip_li: vec![IpAddr::V4(Ipv4Addr::LOCALHOST)],
    is_cn,
    group_id: gid,
  }
}

async fn spawn_mock_doh_server(
  behavior: MockBehavior,
  stop: Rc<AbortSource>,
) -> IoResult<(SocketAddr, Rc<Cell<u32>>)> {
  let driver = hio::current_driver();
  let listener = TcpListener::bind(
    NetCore::new(driver),
    "127.0.0.1:0".parse::<SocketAddr>().unwrap(),
  )?;
  let addr = listener.local_addr()?;
  let hit_cnt = Rc::new(Cell::new(0u32));
  let hit_srv = Rc::clone(&hit_cnt);
  spawn_local(async move {
    loop {
      let mut accept = pin!(listener.accept());
      let mut abort = pin!(stop.aborted());
      let stream_res = poll_fn(|cx| {
        if abort.as_mut().poll(cx).is_ready() {
          return Poll::Ready(None);
        }
        if let Poll::Ready(res) = accept.as_mut().poll(cx) {
          return Poll::Ready(Some(res));
        }
        Poll::Pending
      })
      .await;
      let Some(Ok((mut stream, _))) = stream_res else {
        break;
      };
      hit_srv.set(hit_srv.get() + 1);
      let buf = LocalBufMut::with_cap(4096);
      let (res, buf) = stream.read(buf).await;
      let Ok(n) = res else {
        continue;
      };
      let raw = &buf.as_slice()[..n];
      let body_off = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map_or(raw.len(), |i| i + 4);
      let wire_req = &raw[body_off..];

      match behavior {
        MockBehavior::Http500 => {
          let _ = stream
            .write_all(LocalBuf::copy_from_slice(
              b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            ))
            .await;
        }
        MockBehavior::Answer(ip) => {
          send_mock_dns_resp(&mut stream, wire_req, ip).await;
        }
        MockBehavior::DelayAndAnswer(d, ip) => {
          sleep(d).await;
          send_mock_dns_resp(&mut stream, wire_req, ip).await;
        }
        MockBehavior::TxtAnswer(txt) => {
          let resp_wire = build_txt_resp(wire_req, txt, 60);
          send_mock_wire_resp(&mut stream, &resp_wire).await;
        }
        MockBehavior::EmptyAnswer => {
          let resp_wire = query_to_resp_prefix_with(wire_req, 0x80, 0);
          send_mock_wire_resp(&mut stream, &resp_wire).await;
        }
        MockBehavior::Truncated => {
          let mut resp_wire = query_to_resp_prefix_with(wire_req, 0x80, 0);
          if resp_wire.len() >= 3 {
            resp_wire[2] |= 0x02;
          }
          send_mock_wire_resp(&mut stream, &resp_wire).await;
        }
        MockBehavior::NxDomain => {
          let resp_wire = query_to_resp_prefix_with(wire_req, 0x83, 0);
          send_mock_wire_resp(&mut stream, &resp_wire).await;
        }
        MockBehavior::OversizedContentLength => {
          let _ = stream
            .write_all(LocalBuf::copy_from_slice(
              b"HTTP/1.1 200 OK\r\nContent-Type: application/dns-message\r\nContent-Length: 100000\r\nConnection: close\r\n\r\n",
            ))
            .await;
        }
        MockBehavior::StalledBody(d) => {
          let _ = stream
            .write_all(LocalBuf::copy_from_slice(
              b"HTTP/1.1 200 OK\r\nContent-Type: application/dns-message\r\nContent-Length: 40\r\nConnection: close\r\n\r\n",
            ))
            .await;
          sleep(d).await;
        }
      }
    }
  })
  .detach();
  Ok((addr, hit_cnt))
}

#[test]
fn hedged_race_filters_poison_and_caches_winner() -> Void {
  Runtime::new()?.block_on(async {
    let stop = Rc::new(AbortSource::new());
    // Provider 0: fast poisoned answer (`face:b00c` sinkhole).
    let (bad_addr, _bad_hit_cnt) = spawn_mock_doh_server(
      MockBehavior::Answer("2a03:2880:f136:83:face:b00c:0:25de".parse()?),
      Rc::clone(&stop),
    )
    .await?;
    // Provider 1: HTTP 500 error.
    let (err_addr, _err_hit_cnt) =
      spawn_mock_doh_server(MockBehavior::Http500, Rc::clone(&stop)).await?;
    // Provider 2: delayed good answer in wave 2.
    let good_v6: IpAddr = "2a02:752:0:18::128".parse()?;
    let (good_addr, good_hit_cnt) = spawn_mock_doh_server(
      MockBehavior::DelayAndAnswer(Duration::from_millis(15), good_v6),
      Rc::clone(&stop),
    )
    .await?;

    let cfg = DohCfg {
      provider_li: vec![
        mk_mock_prov("mock-poison", bad_addr, true, 1),
        mk_mock_prov("mock-500", err_addr, false, 2),
        mk_mock_prov("mock-good", good_addr, true, 3),
      ],
      prefer_cn: true,
      wave_size: 2,
      hedge_delay: Duration::from_millis(50),
      attempt_timeout: Duration::from_millis(800),
      total_timeout: Duration::from_millis(2000),
      cache_cap: 32,
    };

    let resolver = DohResolver::new(cfg);
    let li = resolver.resolve_aaaa("dht.libtorrent.org").await?;
    assert_eq!(li.as_slice(), &[good_v6]);
    assert_eq!(good_hit_cnt.get(), 1);

    // Second query must hit cache without contacting mock-good again.
    let li2 = resolver.resolve_aaaa("dht.libtorrent.org").await?;
    assert_eq!(li2.as_slice(), &[good_v6]);
    assert_eq!(good_hit_cnt.get(), 1);

    stop.abort();
    OK
  })
}

#[test]
fn empty_answer_and_nxdomain_do_not_trigger_cooldown() -> Void {
  Runtime::new()?.block_on(async {
    let stop = Rc::new(AbortSource::new());
    let (empty_addr, _) =
      spawn_mock_doh_server(MockBehavior::EmptyAnswer, Rc::clone(&stop)).await?;
    let (nx_addr, _) = spawn_mock_doh_server(MockBehavior::NxDomain, Rc::clone(&stop)).await?;
    let (err_addr, _) = spawn_mock_doh_server(MockBehavior::Http500, Rc::clone(&stop)).await?;

    let resolver_empty = DohResolver::new(DohCfg {
      provider_li: vec![mk_mock_prov("mock-empty", empty_addr, true, 1)],
      attempt_timeout: Duration::from_millis(500),
      total_timeout: Duration::from_millis(1000),
      ..DohCfg::default()
    });
    let err = resolver_empty
      .resolve_aaaa("v4only.example")
      .await
      .unwrap_err();
    assert!(matches!(err, DohError::EmptyAnswer));
    assert_eq!(resolver_empty.stat_li()[0].fail_streak, 0);

    let resolver_nx = DohResolver::new(DohCfg {
      provider_li: vec![
        mk_mock_prov("mock-nx", nx_addr, true, 1),
        mk_mock_prov("mock-500", err_addr, false, 2),
      ],
      wave_size: 2,
      attempt_timeout: Duration::from_millis(500),
      total_timeout: Duration::from_millis(1000),
      ..DohCfg::default()
    });
    let err = resolver_nx.resolve_a("missing.example").await.unwrap_err();
    assert!(matches!(err, DohError::NxDomain));
    let stat_li = resolver_nx.stat_li();
    assert_eq!(stat_li[0].fail_streak, 0);
    assert_eq!(stat_li[1].fail_streak, 1);

    stop.abort();
    OK
  })
}

#[test]
fn winner_does_not_launch_next_wave() -> Void {
  Runtime::new()?.block_on(async {
    let stop = Rc::new(AbortSource::new());
    let good_v4: IpAddr = "93.184.216.34".parse()?;
    let (good_addr, good_hit_cnt) = spawn_mock_doh_server(
      MockBehavior::DelayAndAnswer(Duration::from_millis(10), good_v4),
      Rc::clone(&stop),
    )
    .await?;
    let (err_addr, _) = spawn_mock_doh_server(MockBehavior::Http500, Rc::clone(&stop)).await?;
    let (wave2_addr, wave2_hit_cnt) =
      spawn_mock_doh_server(MockBehavior::Answer(good_v4), Rc::clone(&stop)).await?;

    let resolver = DohResolver::new(DohCfg {
      provider_li: vec![
        mk_mock_prov("wave1-ok", good_addr, true, 1),
        mk_mock_prov("wave1-err", err_addr, true, 2),
        mk_mock_prov("wave2-idle", wave2_addr, false, 3),
      ],
      wave_size: 2,
      hedge_delay: Duration::from_millis(200),
      attempt_timeout: Duration::from_millis(500),
      total_timeout: Duration::from_millis(1000),
      ..DohCfg::default()
    });

    let li = resolver.resolve_a("example.com").await?;
    assert_eq!(li.as_slice(), &[good_v4]);
    assert_eq!(good_hit_cnt.get(), 1);
    assert_eq!(wave2_hit_cnt.get(), 0);

    stop.abort();
    OK
  })
}

#[test]
fn oversized_and_stalled_bodies_respect_limits_and_attempt_timeout() -> Void {
  Runtime::new()?.block_on(async {
    let stop = Rc::new(AbortSource::new());
    let (big_addr, _) =
      spawn_mock_doh_server(MockBehavior::OversizedContentLength, Rc::clone(&stop)).await?;
    let (stall_addr, _) = spawn_mock_doh_server(
      MockBehavior::StalledBody(Duration::from_millis(600)),
      Rc::clone(&stop),
    )
    .await?;

    let resolver = DohResolver::new(DohCfg {
      provider_li: vec![
        mk_mock_prov("mock-big", big_addr, true, 1),
        mk_mock_prov("mock-stall", stall_addr, false, 2),
      ],
      wave_size: 2,
      attempt_timeout: Duration::from_millis(60),
      total_timeout: Duration::from_millis(1000),
      ..DohCfg::default()
    });

    let t0 = Instant::now();
    let err = resolver.resolve_a("stalled.example").await.unwrap_err();
    let elapsed = t0.elapsed();
    assert!(matches!(err, DohError::MalformedWire | DohError::Timeout));
    assert!(elapsed < Duration::from_millis(300));

    // Dropping the query future early must abort spawned attempts cleanly.
    let timed_out = timeout(
      Duration::from_millis(15),
      resolver.resolve_a("drop.example"),
    )
    .await;
    assert!(timed_out.is_err());

    stop.abort();
    OK
  })
}

#[test]
fn resolve_txt_normalizes_and_caches() -> Void {
  Runtime::new()?.block_on(async {
    let stop = Rc::new(AbortSource::new());
    let (txt_addr, hit_cnt) = spawn_mock_doh_server(
      MockBehavior::TxtAnswer(b"211.159.178.231:8489"),
      Rc::clone(&stop),
    )
    .await?;

    let resolver = DohResolver::new(DohCfg {
      provider_li: vec![mk_mock_prov("mock-txt", txt_addr, true, 1)],
      attempt_timeout: Duration::from_millis(500),
      total_timeout: Duration::from_millis(1000),
      ..DohCfg::default()
    });

    let bad = resolver.resolve_txt("bad..example").await.unwrap_err();
    assert!(matches!(bad, DohError::InvalidName));
    assert_eq!(hit_cnt.get(), 0);

    let res1 = resolver.resolve_txt("Stun.EasyTier.cn.").await?;
    assert_eq!(res1, vec!["211.159.178.231:8489".to_owned()]);
    assert_eq!(hit_cnt.get(), 1);

    let res2 = resolver.resolve_txt("stun.easytier.cn").await?;
    assert_eq!(res2, res1);
    assert_eq!(hit_cnt.get(), 1);

    stop.abort();
    OK
  })
}

#[test]
fn truncated_reply_is_penalized_and_sni_normalizes_without_dns_fallback() -> Void {
  Runtime::new()?.block_on(async {
    let stop = Rc::new(AbortSource::new());
    let (trunc_addr, _) = spawn_mock_doh_server(MockBehavior::Truncated, Rc::clone(&stop)).await?;
    let good_v4: IpAddr = "93.184.216.34".parse()?;
    let (ok_addr, _) =
      spawn_mock_doh_server(MockBehavior::Answer(good_v4), Rc::clone(&stop)).await?;

    let trunc_resolver = DohResolver::new(DohCfg {
      provider_li: vec![mk_mock_prov("mock-trunc", trunc_addr, true, 1)],
      attempt_timeout: Duration::from_millis(500),
      total_timeout: Duration::from_millis(1000),
      ..DohCfg::default()
    });
    let err = trunc_resolver.resolve_a("trunc.example").await.unwrap_err();
    assert!(matches!(err, DohError::Dns(DnsError::Truncated)));
    assert_eq!(trunc_resolver.stat_li()[0].fail_streak, 1);

    let mut norm_prov = mk_mock_prov("mock-norm", ok_addr, true, 2);
    norm_prov.sni = " DOH.LOCAL. ".to_owned();
    let norm_resolver = DohResolver::new(DohCfg {
      provider_li: vec![norm_prov],
      attempt_timeout: Duration::from_millis(500),
      total_timeout: Duration::from_millis(1000),
      ..DohCfg::default()
    });
    let t0 = Instant::now();
    let li = norm_resolver.resolve_a("fast.example").await?;
    assert_eq!(li.as_slice(), &[good_v4]);
    assert!(t0.elapsed() < Duration::from_millis(40));

    stop.abort();
    OK
  })
}

#[test]
#[ignore = "requires live internet access"]
fn live_doh_resolve_dht_hosts() -> Void {
  Runtime::new()?.block_on(async {
    let resolver = DohResolver::new(DohCfg::default());
    let (v6, v4) = resolver.resolve_dual("dht.libtorrent.org").await;
    assert!(!v4.is_empty() || !v6.is_empty());
    let (tv6, tv4) = resolver.resolve_dual("dht.transmissionbt.com").await;
    assert!(!tv4.is_empty() || !tv6.is_empty());
    println!("libtorrent: v4={v4:?} v6={v6:?}");
    println!("transmission: v4={tv4:?} v6={tv6:?}");
    println!("stats={:?}", resolver.stat_li());
    let err = resolver
      .resolve_a("nonexistent.invalid.example.")
      .await
      .unwrap_err();
    assert!(matches!(err, DohError::NxDomain | DohError::AllFailed));
    OK
  })
}
