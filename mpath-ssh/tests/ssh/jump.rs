use std::{net::SocketAddr, time::Duration};

use aok::{OK, Void};
use hio::{Runtime, net::current_net_core, tcp::TcpListener, time::timeout};
use mpath_ctl::{ControlChannel, ControlMsg, PeerEndpoint};
use mpath_ssh::{
  CipherKind, Error, SshAuthConfig, SshClient, SshControlChannel, SshTarget,
  test_util::{CtlEchoCfg, MockSshServer, expand_proxy_jump_chain},
};

use crate::common::{insecure_target, key_pem, test_key};

#[test]
fn proxy_jump_chain_rejects_explosive_lists() -> Void {
  let rt = Runtime::new()?;
  rt.block_on(async {
    let mut target = SshTarget::resolve_with_rules("leaf", None, None, None, None, &[]);
    target.proxy_jump_li = (0..20).map(|i| format!("hop{i}")).collect();
    let err = SshClient::connect(&target, &SshAuthConfig::default())
      .await
      .err()
      .expect("expected ProxyJump guard");
    match err {
      Error::Config(msg) => assert!(msg.contains("ProxyJump"), "unexpected message: {msg}"),
      other => panic!("unexpected error: {other}"),
    }
  });
  OK
}

#[test]
fn proxy_jump_direct_tcpip_zero_loopback() -> Void {
  let rt = Runtime::new()?;
  rt.block_on(async {
    let jump_host_key = test_key(51);
    let target_host_key = test_key(52);
    let client_key = test_key(53);
    let client_pem = key_pem(&client_key)?;
    let core = current_net_core();

    let target_listener = TcpListener::bind(core.clone(), SocketAddr::from(([127, 0, 0, 1], 0)))?;
    let target_addr = target_listener.local_addr()?;
    let thk = target_host_key.clone();
    let tcp_pub = client_key.public_key().clone();
    let target_task = rt.spawn(async move {
      let (stream, _) = target_listener.accept().await.expect("accept target");
      let sess = MockSshServer::new(thk)
        .client_key(tcp_pub)
        .cipher(CipherKind::ChaCha20Poly1305)
        .accept(stream)
        .await
        .expect("target accept");
      sess
        .serve_ctl(CtlEchoCfg {
          fixed_reply: Some(b"ssh-ctl-pong"),
          max_msg: 1,
          ..CtlEchoCfg::default()
        })
        .await
        .expect("target serve");
    });

    let jump_listener = TcpListener::bind(core.clone(), SocketAddr::from(([127, 0, 0, 1], 0)))?;
    let jump_addr = jump_listener.local_addr()?;
    let jhk = jump_host_key.clone();
    let jcp = client_key.public_key().clone();
    let jump_task = rt.spawn(async move {
      let (stream, _) = jump_listener.accept().await.expect("accept jump");
      let sess = MockSshServer::new(jhk)
        .client_key(jcp)
        .cipher(CipherKind::ChaCha20Poly1305)
        .accept(stream)
        .await
        .expect("jump accept");
      sess.serve_direct_tcpip().await.expect("jump forward");
    });

    let mut target = insecure_target(target_addr.port());
    target.proxy_jump_li = vec![format!("127.0.0.1:{}", jump_addr.port())];
    let mut auth = SshAuthConfig::default();
    auth.inline_key_li = vec![client_pem];

    let client = SshClient::connect(&target, &auth).await?;
    assert_eq!(client.remote_ip().to_string(), "127.0.0.1");
    let chan = client.exec("msync --server /tmp/dst").await?;
    let ep = PeerEndpoint::ssh(b"tester@127.0.0.1");
    let ctl = SshControlChannel::handshake(chan, ep, "msync".into()).await?;
    ctl
      .send(&ControlMsg::new(0x0105, 77, b"jump-ping".to_vec()))
      .await?;
    let reply = ctl.recv().await?;
    assert_eq!(reply.kind, 0x0106);
    assert_eq!(reply.req_id, 77);
    assert_eq!(reply.payload, b"ssh-ctl-pong");
    let _ = ctl.close().await;
    drop(client);
    // The mock proxy only observes EOF after the client's transport
    // dispatcher is fully dropped, so bound the wait instead of blocking the
    // whole test on mock teardown.
    timeout(Duration::from_millis(500), target_task)
      .await
      .expect("target mock must finish")
      .expect("target mock task");
    // The jump mock only observes EOF once the client's detached transport
    // task is aborted at drop, so bound the wait instead of blocking forever.
    let _ = timeout(Duration::from_millis(500), jump_task).await;
    OK
  })
}

#[test]
fn proxy_jump_multi_hop_and_nested_config() -> Void {
  let rt = Runtime::new()?;
  rt.block_on(async {
    // 1. Nested & hybrid `~/.ssh/config` ProxyJump rules expand iteratively in hop order.
    let rule_li = mpath_ssh::parse_ssh_config_in_dir(
      "Host leaf\n  ProxyJump j1, j2\nHost j1\n  ProxyJump j0\nHost j0\n  HostName 10.0.0.1\n",
      None,
    );
    let leaf = SshTarget::resolve_with_rules("leaf", None, None, None, None, &rule_li);
    let chain = expand_proxy_jump_chain(&leaf, &rule_li)?;
    let host_li: Vec<&str> = chain.iter().map(|t| t.host.as_str()).collect();
    assert_eq!(host_li, ["j0", "j1", "j2", "leaf"]);
    assert_eq!(chain[0].hostname, "10.0.0.1");

    // 8 hops (flat or nested) succeed; 9 hops fail cleanly against MAX_JUMP_HOP = 8.
    let mut flat_8 = SshTarget::resolve_with_rules("leaf", None, None, None, None, &[]);
    flat_8.proxy_jump_li = (0..8).map(|i| format!("h{i}")).collect();
    assert_eq!(expand_proxy_jump_chain(&flat_8, &[])?.len(), 9);

    let mut flat_9 = flat_8;
    flat_9.proxy_jump_li.push("h8".into());
    assert!(matches!(
      expand_proxy_jump_chain(&flat_9, &[]),
      Err(Error::Config(_))
    ));

    let nested_8_rule_li = mpath_ssh::parse_ssh_config_in_dir(
      "Host n0\n  ProxyJump n1\nHost n1\n  ProxyJump n2\nHost n2\n  ProxyJump n3\n\
       Host n3\n  ProxyJump n4\nHost n4\n  ProxyJump n5\nHost n5\n  ProxyJump n6\n\
       Host n6\n  ProxyJump n7\nHost n7\n  ProxyJump n8\n",
      None,
    );
    let n0 = SshTarget::resolve_with_rules("n0", None, None, None, None, &nested_8_rule_li);
    assert_eq!(expand_proxy_jump_chain(&n0, &nested_8_rule_li)?.len(), 9);

    // A self-referencing rule must be rejected by the bounded-depth guard.
    let loop_rule_li = mpath_ssh::parse_ssh_config_in_dir("Host a\n  ProxyJump a\n", None);
    let a = SshTarget::resolve_with_rules("a", None, None, None, None, &loop_rule_li);
    let guard_err = expand_proxy_jump_chain(&a, &loop_rule_li)
      .expect_err("self-referencing ProxyJump must be bounded");
    assert!(
      matches!(&guard_err, Error::Config(msg) if msg.contains("ProxyJump")),
      "unexpected guard error: {guard_err:?}"
    );

    // An empty-host ProxyJump hop must fail with a configuration error.
    let mut bad_hop = SshTarget::resolve_with_rules("leaf", None, None, None, None, &[]);
    bad_hop.proxy_jump_li = vec!["user@:2222".into()];
    assert!(matches!(
      expand_proxy_jump_chain(&bad_hop, &[]),
      Err(Error::Config(_))
    ));

    // 2. End-to-end session through two explicit `direct-tcpip` jump hops.
    let client_key = test_key(54);
    let client_pem = key_pem(&client_key)?;
    let core = current_net_core();

    let target_listener = TcpListener::bind(core.clone(), SocketAddr::from(([127, 0, 0, 1], 0)))?;
    let target_addr = target_listener.local_addr()?;
    let thk = test_key(55);
    let tcp_pub = client_key.public_key().clone();
    let target_task = rt.spawn(async move {
      let (stream, _) = target_listener.accept().await.expect("accept target");
      let sess = MockSshServer::new(thk)
        .client_key(tcp_pub)
        .accept(stream)
        .await
        .expect("target accept");
      sess
        .serve_ctl(CtlEchoCfg {
          fixed_reply: Some(b"multi-hop-pong"),
          max_msg: 1,
          ..CtlEchoCfg::default()
        })
        .await
        .expect("target serve");
    });

    let j2_listener = TcpListener::bind(core.clone(), SocketAddr::from(([127, 0, 0, 1], 0)))?;
    let j2_addr = j2_listener.local_addr()?;
    let j2hk = test_key(56);
    let j2cp = client_key.public_key().clone();
    let j2_task = rt.spawn(async move {
      let (stream, _) = j2_listener.accept().await.expect("accept jump2");
      let sess = MockSshServer::new(j2hk)
        .client_key(j2cp)
        .accept(stream)
        .await
        .expect("jump2 accept");
      sess.serve_direct_tcpip().await.expect("jump2 forward");
    });

    let j1_listener = TcpListener::bind(core.clone(), SocketAddr::from(([127, 0, 0, 1], 0)))?;
    let j1_addr = j1_listener.local_addr()?;
    let j1hk = test_key(57);
    let j1cp = client_key.public_key().clone();
    let j1_task = rt.spawn(async move {
      let (stream, _) = j1_listener.accept().await.expect("accept jump1");
      let sess = MockSshServer::new(j1hk)
        .client_key(j1cp)
        .accept(stream)
        .await
        .expect("jump1 accept");
      sess.serve_direct_tcpip().await.expect("jump1 forward");
    });

    let mut target = insecure_target(target_addr.port());
    target.proxy_jump_li = vec![
      format!("127.0.0.1:{}", j1_addr.port()),
      format!("127.0.0.1:{}", j2_addr.port()),
    ];
    let mut auth = SshAuthConfig::default();
    auth.inline_key_li = vec![client_pem];

    let client = SshClient::connect(&target, &auth).await?;
    let chan = client.exec("msync --server /tmp/multi-hop").await?;
    let ctl =
      SshControlChannel::handshake(chan, PeerEndpoint::ssh(b"tester@127.0.0.1"), "msync".into())
        .await?;
    ctl
      .send(&ControlMsg::new(0x0105, 88, b"multi-hop-ping".to_vec()))
      .await?;
    let reply = ctl.recv().await?;
    assert_eq!(reply.kind, 0x0106);
    assert_eq!(reply.req_id, 88);
    assert_eq!(reply.payload, b"multi-hop-pong");
    let _ = ctl.close().await;
    drop(client);
    timeout(Duration::from_millis(500), target_task)
      .await
      .expect("multi-hop target must finish")
      .expect("multi-hop target task");
    let _ = timeout(Duration::from_millis(500), j2_task).await;
    let _ = timeout(Duration::from_millis(500), j1_task).await;
    OK
  })
}
