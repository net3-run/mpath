use std::{fs, net::SocketAddr, time::Duration};

use aok::{OK, Void};
use hio::{
  Runtime,
  buf::{AsyncReadRent, WriteRentExt},
  net::current_net_core,
  tcp::TcpListener,
  time::timeout,
};
use mpath_ctl::{ControlChannel, ControlMsg, EndpointKind, PeerEndpoint};
use mpath_ssh::{
  CipherKind, Error, HostKeyPolicy, SshAuthConfig, SshClient, SshControlChannel,
  test_util::{CtlEchoCfg, MockCipher, MockSshServer},
  verify_known_host,
};

use crate::common::{insecure_target, key_pem, temp_path, test_key};

#[test]
fn mock_ssh_kex_both_ciphers_ctl_and_exit_127() -> Void {
  let rt = Runtime::new()?;
  rt.block_on(async {
    let host_key = test_key(11);
    let client_key = test_key(22);
    let client_pem = key_pem(&client_key)?;
    let core = current_net_core();

    for (cipher_kind, missing_cmd) in [
      (CipherKind::ChaCha20Poly1305, false),
      (CipherKind::Aes256Gcm, false),
      (CipherKind::Aes128Gcm, false),
      (CipherKind::ChaCha20Poly1305, true),
    ] {
      let listener = TcpListener::bind(core.clone(), SocketAddr::from(([127, 0, 0, 1], 0)))?;
      let addr = listener.local_addr()?;
      let srv = MockSshServer::new(host_key.clone())
        .client_key(client_key.public_key().clone())
        .cipher(cipher_kind);
      let srv_task = rt.spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept");
        let sess = srv.accept(stream).await.expect("mock accept");
        sess
          .serve_ctl(CtlEchoCfg {
            missing_cmd,
            fixed_reply: Some(b"ssh-ctl-pong"),
            max_msg: if missing_cmd { 0 } else { 1 },
            ..CtlEchoCfg::default()
          })
          .await
          .expect("mock serve");
      });

      let target = insecure_target(addr.port());
      let mut auth = SshAuthConfig::default();
      auth.inline_key_li = vec![client_pem.clone()];
      let client = SshClient::connect(&target, &auth).await?;
      assert_eq!(client.remote_ip().to_string(), "127.0.0.1");
      let chan = client.exec("msync --server /tmp/dst").await?;
      let ep = PeerEndpoint::ssh(b"tester@127.0.0.1");
      if missing_cmd {
        let err = match SshControlChannel::handshake(chan, ep, "msync".into()).await {
          Ok(_) => panic!("expected exit 127 RemoteCommandNotFound"),
          Err(e) => e,
        };
        assert!(matches!(err, Error::RemoteCommandNotFound { .. }));
      } else {
        let ctl = SshControlChannel::handshake(chan, ep.clone(), "msync".into()).await?;
        assert_eq!(ctl.remote_endpoint().kind, EndpointKind::Ssh);
        ctl
          .send(&ControlMsg::new(0x0105, 9, b"ssh-ctl-ping".to_vec()))
          .await?;
        let reply = ctl.recv().await?;
        assert_eq!(reply.kind, 0x0106);
        assert_eq!(reply.req_id, 9);
        assert_eq!(reply.payload, b"ssh-ctl-pong");
      }
      timeout(Duration::from_millis(500), srv_task)
        .await
        .expect("rekey mock must finish")
        .expect("rekey mock task");
    }

    // Verify SshControlChannel handles a split frame trailing after an earlier frame in the same packet.
    {
      use mpath_codec::encode_u32_framed;

      let listener = TcpListener::bind(core.clone(), SocketAddr::from(([127, 0, 0, 1], 0)))?;
      let addr = listener.local_addr()?;
      let hk = host_key.clone();
      let cp = client_key.public_key().clone();
      let srv_task = rt.spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept");
        let mut sess = MockSshServer::new(hk)
          .client_key(cp)
          .accept(stream)
          .await
          .expect("mock accept");
        let open = sess.accept_channel_open().await.expect("open");
        let _cmd = sess.accept_exec(open.local_id).await.expect("exec");
        sess.send_prelude(open.local_id).await.expect("prelude");
        let f1 = encode_u32_framed(&ControlMsg::new(0x0106, 1, b"first".to_vec()), 64).expect("f1");
        let f2 =
          encode_u32_framed(&ControlMsg::new(0x0106, 2, b"second-split".to_vec()), 64).expect("f2");
        let mut first_chunk = f1;
        let split_at = 6.min(f2.len());
        first_chunk.extend_from_slice(&f2[..split_at]);
        sess
          .send_channel_data(open.local_id, &first_chunk)
          .await
          .expect("send chunk 1");
        sess
          .send_channel_data(open.local_id, &f2[split_at..])
          .await
          .expect("send chunk 2");
      });

      let target = insecure_target(addr.port());
      let mut auth = SshAuthConfig::default();
      auth.inline_key_li = vec![client_pem.clone()];
      let client = SshClient::connect(&target, &auth).await?;
      let chan = client.exec("msync --server /tmp/split").await?;
      let ctl =
        SshControlChannel::handshake(chan, PeerEndpoint::ssh(b"tester@127.0.0.1"), "msync".into())
          .await?;
      let m1 = ctl.recv().await?;
      assert_eq!(m1.req_id, 1);
      assert_eq!(m1.payload, b"first");
      let m2 = ctl.recv().await?;
      assert_eq!(m2.req_id, 2);
      assert_eq!(m2.payload, b"second-split");
      timeout(Duration::from_millis(500), srv_task)
        .await
        .expect("split-frame mock must finish")
        .expect("split-frame mock task");
    }
    OK
  })
}

#[test]
fn strict_kex_rejects_pre_newkeys_ignore_and_validates_alias_hostname() -> Void {
  let rt = Runtime::new()?;
  rt.block_on(async {
    // 1. Pre-NEWKEYS SSH_MSG_IGNORE injection must fail strict KEX (Terrapin mitigation).
    let core = current_net_core();
    let listener = TcpListener::bind(core.clone(), SocketAddr::from(([127, 0, 0, 1], 0)))?;
    let addr = listener.local_addr()?;
    let srv_task = rt.spawn(async move {
      let (stream, _) = listener.accept().await.expect("accept");
      let (mut rd, mut wr) = stream.into_split();
      let (res, _) = wr
        .write_all(b"SSH-2.0-mock_terrapin_1.0\r\n".to_vec())
        .await;
      res.expect("banner");
      let mut out = MockCipher::none();
      let (res, _) = wr.write_all(out.seal(0, &[2, 0, 0, 0, 0])).await;
      res.expect("ignore");
      // Keep the write half open while draining until the client closes after rejecting SSH_MSG_IGNORE.
      loop {
        let (r, _) = rd.read(Vec::with_capacity(256)).await;
        match r {
          Ok(0) | Err(_) => break,
          Ok(_) => {}
        }
      }
      drop(wr);
    });

    let target = insecure_target(addr.port());
    let auth = SshAuthConfig::default();
    let err = match SshClient::connect(&target, &auth).await {
      Ok(_) => panic!("pre-NEWKEYS SSH_MSG_IGNORE must fail"),
      Err(e) => e,
    };
    assert!(matches!(err, Error::Protocol(_)), "unexpected err: {err:?}");
    let _ = srv_task.await;

    // 2. Host alias resolving to a hostname with conflicting key in known_hosts must fail.
    let kh = temp_path("alias-known-hosts");
    let right_host = test_key(31);
    let other_host = test_key(32);
    verify_known_host(
      "127.0.0.1",
      addr.port(),
      other_host.public_key(),
      Some(&kh),
      HostKeyPolicy::AcceptNew,
    )?;

    let listener2 = TcpListener::bind(core.clone(), SocketAddr::from(([127, 0, 0, 1], 0)))?;
    let addr2 = listener2.local_addr()?;
    verify_known_host(
      "127.0.0.1",
      addr2.port(),
      other_host.public_key(),
      Some(&kh),
      HostKeyPolicy::AcceptNew,
    )?;
    let client_key = test_key(33);
    let hk2 = right_host.clone();
    let cp2 = client_key.public_key().clone();
    let srv_task2 = rt.spawn(async move {
      let (stream, _) = listener2.accept().await.expect("accept");
      // The client aborts on the host-key mismatch, so this ends with `Closed`.
      let _ = MockSshServer::new(hk2).client_key(cp2).accept(stream).await;
    });
    let mut alias_target = insecure_target(addr2.port());
    alias_target.host = "fresh-alias.example".into();
    alias_target.host_key_policy = HostKeyPolicy::AcceptNew;
    alias_target.known_hosts_path = Some(kh.clone());
    let alias_err = match SshClient::connect(&alias_target, &auth).await {
      Ok(_) => panic!("alias resolving to mismatched known hostname must fail"),
      Err(e) => e,
    };
    assert!(matches!(alias_err, Error::HostKeyMismatch { .. }));
    let _ = srv_task2.await;
    let _ = fs::remove_file(&kh);

    // 3. Banner lines exceeding 255 bytes must be rejected even when `\n` arrives in one read.
    let listener3 = TcpListener::bind(core, SocketAddr::from(([127, 0, 0, 1], 0)))?;
    let addr3 = listener3.local_addr()?;
    let srv_task3 = rt.spawn(async move {
      let (stream, _) = listener3.accept().await.expect("accept");
      let (_rd, mut wr) = stream.into_split();
      let mut long_banner = b"SSH-2.0-".to_vec();
      long_banner.resize(260, b'x');
      long_banner.extend_from_slice(b"\r\n");
      let _ = wr.write_all(long_banner).await;
    });
    let banner_err = match SshClient::connect(&insecure_target(addr3.port()), &auth).await {
      Ok(_) => panic!("oversized banner line must fail"),
      Err(e) => e,
    };
    assert!(
      matches!(banner_err, Error::Protocol(_)),
      "unexpected err: {banner_err:?}"
    );
    let _ = srv_task3.await;
    OK
  })
}
