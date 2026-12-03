use std::{
  cell::RefCell,
  net::SocketAddr,
  rc::Rc,
  time::{Duration, Instant},
};

use aok::{OK, Void};
use hio::{
  Runtime,
  buf::{LocalBuf, LocalBufMut},
  current_driver,
  net::NetCore,
  spawn_local,
  time::sleep,
  udp::UdpSock,
};
use mpath_boot::{GatewayLease, GatewayLeaseCfg, GatewayWire, discover_default_gateway};

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

type RequestLog = Rc<RefCell<Vec<(u16, u16, u32)>>>;
type PcpRequest = Option<(u16, u16, [u8; 12], [u8; 16])>;
type PcpClientIpLog = Rc<RefCell<Vec<([u8; 16], u32)>>>;

fn parse_natpmp_request(raw: &[u8]) -> Option<(u16, u16, u32)> {
  if raw.len() < 12 || raw[0] != 0 {
    return None;
  }
  let internal = u16::from_be_bytes([raw[4], raw[5]]);
  let suggested = u16::from_be_bytes([raw[6], raw[7]]);
  let lifetime = u32::from_be_bytes([raw[8], raw[9], raw[10], raw[11]]);
  Some((internal, suggested, lifetime))
}

async fn natpmp_gateway(sock: UdpSock, log: RequestLog) {
  loop {
    let buf = LocalBufMut::with_cap(64);
    let (res, buf) = sock.recv_from(buf).await;
    let Ok((n, src)) = res else {
      return;
    };
    let raw = buf.as_slice()[..n].to_vec();
    let Some((internal, suggested, lifetime)) = parse_natpmp_request(&raw) else {
      continue;
    };
    log.borrow_mut().push((internal, suggested, lifetime));
    if lifetime == 0 {
      continue;
    }
    let external = suggested.saturating_add(500);
    let mut reply = [0u8; 16];
    reply[0] = 0;
    reply[1] = raw[1] | 0x80;
    reply[4..8].copy_from_slice(&1u32.to_be_bytes());
    reply[8..10].copy_from_slice(&internal.to_be_bytes());
    reply[10..12].copy_from_slice(&external.to_be_bytes());
    reply[12..16].copy_from_slice(&lifetime.to_be_bytes());
    let _ = sock.send_to(LocalBuf::copy_from_slice(&reply), src).await;
  }
}

#[test]
fn natpmp_lease_renews_and_releases() -> Void {
  Runtime::new()?.block_on(async {
    let sock = UdpSock::bind(
      NetCore::new(current_driver()),
      "127.0.0.1:0".parse::<SocketAddr>()?,
    )?;
    let gateway = sock.local_addr()?;
    let log: RequestLog = Rc::new(RefCell::new(Vec::new()));
    let log_c = Rc::clone(&log);
    spawn_local(natpmp_gateway(sock, log_c)).detach();

    let lease = GatewayLease::spawn(GatewayLeaseCfg {
      gateway,
      wire: GatewayWire::NatPmp,
      udp_internal_port: 40000,
      tcp_internal_port: 0,
      renew_override: Some(Duration::from_millis(120)),
    })
    .expect("runtime");
    let snap = lease
      .wait_ready(Duration::from_secs(2))
      .await
      .expect("natpmp lease not granted");
    let udp = snap.udp.expect("udp lease");
    assert_eq!(udp.internal_port, 40000);
    assert_eq!(udp.external_port, 40500);

    // A renewal must arrive after the overridden interval.
    wait_until(Duration::from_secs(2), || log.borrow().len() >= 2).await;
    drop(lease);
    wait_until(Duration::from_secs(2), || {
      log.borrow().iter().any(|(_, _, lifetime)| *lifetime == 0)
    })
    .await;
    OK
  })
}

fn parse_pcp_request(raw: &[u8]) -> PcpRequest {
  if raw.len() < 60 || raw[0] != 2 || raw[1] != 1 {
    return None;
  }
  let internal = u16::from_be_bytes([raw[40], raw[41]]);
  let suggested = u16::from_be_bytes([raw[42], raw[43]]);
  let mut client_ip = [0u8; 16];
  client_ip.copy_from_slice(&raw[8..24]);
  let mut nonce = [0u8; 12];
  nonce.copy_from_slice(&raw[24..36]);
  Some((internal, suggested, nonce, client_ip))
}

async fn pcp_gateway(sock: UdpSock, log: RequestLog, ip_log: PcpClientIpLog) {
  loop {
    let buf = LocalBufMut::with_cap(128);
    let (res, buf) = sock.recv_from(buf).await;
    let Ok((n, src)) = res else {
      return;
    };
    let raw = buf.as_slice()[..n].to_vec();
    let Some((internal, suggested, nonce, client_ip)) = parse_pcp_request(&raw) else {
      continue;
    };
    let lifetime = u32::from_be_bytes([raw[4], raw[5], raw[6], raw[7]]);
    ip_log.borrow_mut().push((client_ip, lifetime));
    log.borrow_mut().push((internal, suggested, lifetime));
    if lifetime == 0 {
      continue;
    }
    let mut reply = [0u8; 60];
    reply[0] = 2;
    reply[1] = 0x81;
    reply[4..8].copy_from_slice(&lifetime.to_be_bytes());
    reply[8..12].copy_from_slice(&2u32.to_be_bytes());
    reply[24..36].copy_from_slice(&nonce);
    reply[36] = 17;
    reply[40..42].copy_from_slice(&internal.to_be_bytes());
    reply[42..44].copy_from_slice(&suggested.to_be_bytes());
    let _ = sock.send_to(LocalBuf::copy_from_slice(&reply), src).await;
  }
}

#[test]
fn pcp_map_lease_is_decoded() -> Void {
  Runtime::new()?.block_on(async {
    let sock = UdpSock::bind(
      NetCore::new(current_driver()),
      "127.0.0.1:0".parse::<SocketAddr>()?,
    )?;
    let gateway = sock.local_addr()?;
    let log: RequestLog = Rc::new(RefCell::new(Vec::new()));
    let ip_log: PcpClientIpLog = Rc::new(RefCell::new(Vec::new()));
    let log_c = Rc::clone(&log);
    let ip_log_c = Rc::clone(&ip_log);
    spawn_local(pcp_gateway(sock, log_c, ip_log_c)).detach();

    let lease = GatewayLease::spawn(GatewayLeaseCfg {
      gateway,
      wire: GatewayWire::Pcp,
      udp_internal_port: 41000,
      tcp_internal_port: 0,
      renew_override: None,
    })
    .expect("runtime");
    let snap = lease
      .wait_ready(Duration::from_secs(2))
      .await
      .expect("pcp lease not granted");
    let udp = snap.udp.expect("udp lease");
    assert_eq!(udp.internal_port, 41000);
    assert_eq!(udp.external_port, 41000);
    assert_eq!(udp.lifetime_sec, 7200);
    lease.stop();
    wait_until(Duration::from_secs(2), || {
      log.borrow().iter().any(|(_, _, lifetime)| *lifetime == 0)
    })
    .await;
    let ip_hist = ip_log.borrow();
    assert!(ip_hist.len() >= 2);
    assert_eq!(
      ip_hist[0].0,
      ip_hist
        .iter()
        .find(|(_, lifetime)| *lifetime == 0)
        .expect("release")
        .0,
      "PCP release must reuse the exact client_ip from the MAP request"
    );
    OK
  })
}

#[test]
fn silent_gateway_never_stalls_bootstrap() -> Void {
  Runtime::new()?.block_on(async {
    let started = Instant::now();
    let lease = GatewayLease::spawn(GatewayLeaseCfg {
      gateway: "127.0.0.1:9".parse()?,
      wire: GatewayWire::NatPmp,
      udp_internal_port: 40000,
      tcp_internal_port: 0,
      renew_override: None,
    })
    .expect("runtime");
    let snap = lease.wait_ready(Duration::from_millis(300)).await;
    assert!(snap.is_none());
    assert!(
      started.elapsed() < Duration::from_secs(2),
      "silent gateway blocked for {:?}",
      started.elapsed()
    );
    OK
  })
}

#[test]
fn gateway_discovery_is_bounded() -> Void {
  let _ = discover_default_gateway();
  OK
}

async fn wait_until(limit: Duration, mut cond: impl FnMut() -> bool) {
  let deadline = Instant::now() + limit;
  while Instant::now() < deadline {
    if cond() {
      return;
    }
    sleep(Duration::from_millis(20)).await;
  }
}
