use std::{
  cell::RefCell,
  io::{Error as IoError, ErrorKind, Result as IoResult},
  net::{SocketAddr, TcpListener as StdTcpListener},
  rc::Rc,
  time::Duration,
};

use aok::{OK, Void};
use mpath_link::{AsyncLink, Error as LinkError, LinkCaps, LinkId, LinkKind};
use mpath_qio::{LocalSlabPool, TcpLink, TcpListener, tcp_rx_cap};
use qio::{Runtime, spawn_local, sync::Notify, time::timeout};

/// The attached-TCP RX page must always be allocatable, otherwise the pump
/// stops silently and the session keeps a dead path forever.
#[test]
fn tcp_rx_cap_always_allocatable() {
  let pool = LocalSlabPool::new(2);
  let mut mtu_li = vec![1u16, 576, 1460, 9000, 32_768, 65_516, 65_517, u16::MAX];
  mtu_li.sort_unstable();
  for mtu in mtu_li {
    let cap = tcp_rx_cap(mtu);
    assert!(cap >= 20 + 12, "mtu {mtu} cap {cap}");
    let page = pool.take_for(cap);
    let page = page.unwrap_or_else(|| panic!("mtu {mtu} cap {cap} unallocatable"));
    assert!(page.capacity() >= cap, "mtu {mtu} cap {cap}");
  }
  // A default carrier MTU still fits a full sealed frame plus the obfs header.
  assert!(tcp_rx_cap(1460) >= 1460 + 20);
}

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

#[test]
fn tcp_framed_roundtrip_and_eof() -> Void {
  Runtime::new()?.block_on(async {
    let bind_addr: SocketAddr = "127.0.0.1:0".parse()?;
    let listener = TcpListener::bind(bind_addr).await?;
    assert_eq!(listener.local_addr().kind, LinkKind::TcpV4);
    let target: SocketAddr = listener.local_addr().to_socket_addr()?;

    let cli_fut = TcpLink::connect(target, LinkId(1));
    let srv_fut = listener.accept(LinkId(2));
    let (cli_res, srv_res) = (cli_fut.await, srv_fut.await);
    let cli = cli_res?;
    let srv = srv_res?;

    assert!(cli.meta().caps.contains(LinkCaps::RELIABLE_STREAM));
    assert!(srv.meta().caps.contains(LinkCaps::RELIABLE_STREAM));

    let payload_li: [&[u8]; 3] = [b"hello-tcp-frame-1", &[0x5Au8; 1380], b"final-frame-3"];
    let dst = *cli.remote_addr();
    for &p in &payload_li {
      let buf = p.to_vec();
      let (res, returned) = cli.send_to(&dst, buf).await;
      assert_eq!(res?, p.len());
      assert_eq!(returned, p);
    }

    for &expected in &payload_li {
      let rx_buf = Vec::with_capacity(2048);
      let (res, out) = srv.recv_from(rx_buf).await;
      let (len, src) = res?;
      assert_eq!(len, expected.len());
      assert_eq!(&out[..len], expected);
      assert_eq!(src.kind, LinkKind::TcpV4);
    }

    drop(cli);
    let (eof_res, _) = srv.recv_from(Vec::with_capacity(64)).await;
    assert!(matches!(eof_res, Err(LinkError::Closed)));
    OK
  })
}

fn free_loopback_port() -> IoResult<u16> {
  let sock = StdTcpListener::bind("127.0.0.1:0")?;
  Ok(sock.local_addr()?.port())
}

#[test]
fn sim_open_reuse_connects_both_loopback_peers() -> Void {
  Runtime::new()?.block_on(async {
    let a: SocketAddr = ([127, 0, 0, 1], free_loopback_port()?).into();
    let b: SocketAddr = ([127, 0, 0, 1], free_loopback_port()?).into();
    let link_li = Rc::new(RefCell::new([None::<TcpLink>, None::<TcpLink>]));
    let done_cnt = Rc::new(RefCell::new(0u8));
    let notify = Rc::new(Notify::new());

    for (idx, (local, remote)) in [(a, b), (b, a)].into_iter().enumerate() {
      let link_c = Rc::clone(&link_li);
      let done_c = Rc::clone(&done_cnt);
      let wake = Rc::clone(&notify);
      let id = LinkId(u32::try_from(idx + 1).unwrap_or(u32::MAX));
      spawn_local(async move {
        if let Ok(link) = TcpLink::sim_open_reuse(local, remote, id, Duration::from_secs(3)).await {
          link_c.borrow_mut()[idx] = Some(link);
        }
        *done_c.borrow_mut() += 1;
        wake.notify_one();
      })
      .detach();
    }

    while *done_cnt.borrow() < 2 {
      notify.notified().await;
    }
    let (link_a, link_b) = {
      let mut slot = link_li.borrow_mut();
      (
        slot[0].take().expect("peer a simultaneous-open link"),
        slot[1].take().expect("peer b simultaneous-open link"),
      )
    };

    // Both endpoints must share one connection; a crossed accept/connect pair
    // would leave each side writing into a socket the peer never reads.
    let a_dst = *link_a.remote_addr();
    assert_eq!(link_a.send_to(&a_dst, b"from-a".to_vec()).await.0?, 6);
    let (res, buf) = timeout(
      Duration::from_secs(2),
      link_b.recv_from(Vec::with_capacity(64)),
    )
    .await
    .map_err(|_| IoError::new(ErrorKind::TimedOut, "peer b recv timeout"))?;
    let (len, _src) = res?;
    assert_eq!(&buf[..len], b"from-a");

    let b_dst = *link_b.remote_addr();
    assert_eq!(link_b.send_to(&b_dst, b"from-b".to_vec()).await.0?, 6);
    let (res, buf) = timeout(
      Duration::from_secs(2),
      link_a.recv_from(Vec::with_capacity(64)),
    )
    .await
    .map_err(|_| IoError::new(ErrorKind::TimedOut, "peer a recv timeout"))?;
    let (len, _src) = res?;
    assert_eq!(&buf[..len], b"from-b");
    OK
  })
}
