use std::net::SocketAddr;

use aok::{OK, Void};
use compio::runtime::Runtime;
use mpath_link::{AsyncLink, Error as LinkError, LinkCaps, LinkId, LinkKind};
use mpath_link_tcp::{CompioTcpLink, CompioTcpListener};

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

#[test]
fn tcp_framed_roundtrip_and_eof() -> Void {
  Runtime::new()?.block_on(async {
    let bind_addr: SocketAddr = "127.0.0.1:0".parse()?;
    let listener = CompioTcpListener::bind(bind_addr).await?;
    assert_eq!(listener.local_addr().kind, LinkKind::TcpV4);
    let target: SocketAddr = listener.local_addr().to_socket_addr()?;

    let cli_fut = CompioTcpLink::connect(target, LinkId(1));
    let srv_fut = listener.accept(LinkId(2));
    let (cli_res, srv_res) = (cli_fut.await, srv_fut.await);
    let cli = cli_res?;
    let srv = srv_res?;

    assert!(cli.meta().caps.contains(LinkCaps::RELIABLE_STREAM));
    assert!(srv.meta().caps.contains(LinkCaps::RELIABLE_STREAM));

    let payloads: [&[u8]; 3] = [b"hello-tcp-frame-1", &[0x5Au8; 1380], b"final-frame-3"];
    let dst = *cli.remote_addr();
    for &p in &payloads {
      let buf = p.to_vec();
      let (res, returned) = cli.send_to(&dst, buf).await;
      assert_eq!(res?, p.len());
      assert_eq!(returned, p);
    }

    for &expected in &payloads {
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
