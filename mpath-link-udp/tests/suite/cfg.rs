//! Config port-resolution bounds, buffer clamping and the `LinkFactory`
//! entry that third-party registries use.

use std::{
  io::{Error as IoError, ErrorKind},
  net::SocketAddr,
};

use aok::{OK, Void};
use mpath_link::{DatagramLink, Error as LinkError, LinkAddr, LinkFactory, LinkId, LinkKind};
use mpath_link_udp::{
  BUF_SIZE_DEFAULT, BUF_SIZE_MAX, BUF_SIZE_MIN, Error, MTU_HINT_DEFAULT, PORT_CNT_MAX, UdpConfig,
  UdpLink,
};

use super::util::{MTU, bind_cfg, dst4, wait_recv};

/// Disjoint ephemeral-ish port for the factory test.
const PORT_HINT: u16 = 43820;

#[test]
fn port_resolution_and_clamp_bounds() -> Void {
  let zero_cnt = UdpConfig {
    port_cnt: 0,
    ..UdpConfig::default()
  };
  assert!(matches!(zero_cnt.port_resolved(), Err(Error::PortCnt)));
  let over_cnt = UdpConfig {
    port_cnt: (PORT_CNT_MAX + 1) as u8,
    ..UdpConfig::default()
  };
  assert!(matches!(over_cnt.port_resolved(), Err(Error::PortCnt)));
  let full_cnt = UdpConfig {
    port_cnt: PORT_CNT_MAX as u8,
    ..UdpConfig::default()
  };
  assert_eq!(full_cnt.port_resolved()?.len(), PORT_CNT_MAX);

  let conf = UdpConfig {
    port_li: vec![0; PORT_CNT_MAX + 1],
    ..UdpConfig::default()
  };
  let Err(Error::TooManyPort { max, got }) = conf.port_resolved() else {
    return aok::err!("expected TooManyPort");
  };
  assert_eq!((max, got), (PORT_CNT_MAX, PORT_CNT_MAX + 1));

  // Zero falls back to the documented default; out-of-range values clamp.
  assert_eq!(UdpConfig::default().buf_size_effective(), BUF_SIZE_DEFAULT);
  let tiny = UdpConfig {
    buf_size: 1,
    ..UdpConfig::default()
  };
  assert_eq!(tiny.buf_size_effective(), BUF_SIZE_MIN);
  let huge = UdpConfig {
    buf_size: BUF_SIZE_MAX << 1,
    ..UdpConfig::default()
  };
  assert_eq!(huge.buf_size_effective(), BUF_SIZE_MAX);
  assert_eq!(UdpConfig::default().mtu_effective(), MTU_HINT_DEFAULT);
  OK
}

#[test]
fn factory_binds_on_port_hint_and_rejects_non_udp() -> Void {
  let conf = UdpConfig::default();
  let mut local = LinkAddr::unspec(LinkKind::UdpV4);
  local.port_hint = PORT_HINT;

  let mut link = conf.create(LinkId(12), &local)?;
  assert_eq!(link.meta().id, LinkId(12));
  assert_eq!(link.meta().local.port_hint, PORT_HINT);
  // Wildcard bind: the bound ip is 0.0.0.0 but the port hint is honored.
  let Some(bound) = link.pool().local() else {
    return aok::err!("closed pool");
  };
  assert_eq!(bound, SocketAddr::from(([0, 0, 0, 0], PORT_HINT)));

  // A freshly bound link receives nothing (non-blocking semantics).
  let mut buf = [0u8; MTU];
  assert!(link.try_recv(&mut buf)?.is_none());

  let bad = LinkAddr::unspec(LinkKind::InMemory);
  assert!(matches!(
    conf.create(LinkId(13), &bad),
    Err(LinkError::Addr)
  ));
  OK
}

#[test]
fn would_block_semantics_on_empty_queues() -> Void {
  const PORT_RX: u16 = 43830;
  const PORT_TX: u16 = 43831;
  let mut rx = UdpLink::bind(&bind_cfg(&[PORT_RX]), LinkId(14), LinkKind::UdpV4)?;
  let mut tx = UdpLink::bind(&bind_cfg(&[PORT_TX]), LinkId(15), LinkKind::UdpV4)?;

  // Empty receive queue: Ok(None), never a blocking call.
  let mut buf = [0u8; MTU];
  assert!(rx.try_recv(&mut buf)?.is_none());
  assert_eq!(tx.try_send(&dst4(PORT_RX), b"drop me")?, 7);
  let Some((7, ..)) = wait_recv(&mut rx, &mut buf) else {
    return aok::err!("lost the queued datagram");
  };
  assert!(rx.try_recv(&mut buf)?.is_none());

  // The crate error keeps WouldBlock classification for send paths and maps
  // pool-level failures onto the trait error's matching variants.
  let blk = Error::Io(IoError::from(ErrorKind::WouldBlock));
  assert!(blk.is_would_block());
  assert!(!Error::Closed.is_would_block());
  assert!(matches!(Error::PortCnt.into_link(), LinkError::Config));
  assert!(matches!(
    Error::TooManyPort {
      max: PORT_CNT_MAX,
      got: 65
    }
    .into_link(),
    LinkError::Config
  ));
  OK
}
