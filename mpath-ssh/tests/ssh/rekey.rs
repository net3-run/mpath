use std::{net::SocketAddr, rc::Rc, time::Duration};

use aok::{OK, Void};
use hio::{
  Runtime,
  net::current_net_core,
  tcp::TcpListener,
  time::{sleep, timeout},
};
use mpath_ctl::{ControlChannel, ControlMsg, PeerEndpoint};
use mpath_ssh::{
  CipherKind, SshAuthConfig, SshClient, SshControlChannel,
  test_util::{CtlEchoCfg, MockSshServer},
};

use crate::common::{insecure_target, key_pem, test_key};

#[test]
fn ssh_rekey_server_initiated_and_client_byte_threshold() -> Void {
  let rt = Runtime::new()?;
  rt.block_on(async {
    let host_key = test_key(61);
    let client_key = test_key(62);
    let client_pem = key_pem(&client_key)?;
    let core = current_net_core();

    // 1. Server-initiated rekey with in-flight ControlMsg queued just before SSH_MSG_KEXINIT.
    {
      let listener = TcpListener::bind(core.clone(), SocketAddr::from(([127, 0, 0, 1], 0)))?;
      let addr = listener.local_addr()?;
      let hk = host_key.clone();
      let cp = client_key.public_key().clone();
      let srv_task = rt.spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept");
        let sess = MockSshServer::new(hk)
          .client_key(cp)
          .cipher(CipherKind::ChaCha20Poly1305)
          .accept(stream)
          .await
          .expect("mock accept");
        sess
          .serve_ctl(CtlEchoCfg {
            pre_send: Some(ControlMsg::new(
              0x0106,
              1,
              b"inflight-before-rekey".to_vec(),
            )),
            server_rekey: true,
            ..CtlEchoCfg::default()
          })
          .await
          .expect("mock serve");
      });
      let target = insecure_target(addr.port());
      let mut auth = SshAuthConfig::default();
      auth.inline_key_li = vec![client_pem.clone()];
      let client = SshClient::connect(&target, &auth).await?;
      let chan = client.exec("msync --server /tmp/rekey").await?;
      let ctl =
        SshControlChannel::handshake(chan, PeerEndpoint::ssh(b"tester@127.0.0.1"), "msync".into())
          .await?;
      let first = ctl.recv().await?;
      assert_eq!(first.req_id, 1);
      assert_eq!(first.payload, b"inflight-before-rekey");
      ctl
        .send(&ControlMsg::new(0x0105, 2, b"after-server-rekey".to_vec()))
        .await?;
      let second = ctl.recv().await?;
      assert_eq!(second.req_id, 2);
      assert_eq!(second.payload, b"after-server-rekey");
      assert_eq!(client.rekey_cnt(), 1);
      let _ = ctl.close().await;
      drop(ctl);
      drop(client);
      timeout(Duration::from_millis(500), srv_task)
        .await
        .expect("rekey mock must finish")
        .expect("rekey mock task");
    }

    // 2. Client-initiated rekey triggered by byte threshold across all AEAD ciphers.
    for cipher_kind in [
      CipherKind::ChaCha20Poly1305,
      CipherKind::Aes256Gcm,
      CipherKind::Aes128Gcm,
    ] {
      let listener = TcpListener::bind(core.clone(), SocketAddr::from(([127, 0, 0, 1], 0)))?;
      let addr = listener.local_addr()?;
      let hk = host_key.clone();
      let cp = client_key.public_key().clone();
      let srv_task = rt.spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept");
        let sess = MockSshServer::new(hk)
          .client_key(cp)
          .cipher(cipher_kind)
          .accept(stream)
          .await
          .expect("mock accept");
        sess
          .serve_ctl(CtlEchoCfg::default())
          .await
          .expect("mock serve");
      });
      let target = insecure_target(addr.port());
      let mut auth = SshAuthConfig::default();
      auth.inline_key_li = vec![client_pem.clone()];
      auth.rekey_byte_limit = Some(2048);
      let client = SshClient::connect(&target, &auth).await?;
      let chan = client.exec("msync --server /tmp/rekey").await?;
      let ctl =
        SshControlChannel::handshake(chan, PeerEndpoint::ssh(b"tester@127.0.0.1"), "msync".into())
          .await?;
      for idx in 0..3u32 {
        let payload = vec![b'A' + idx as u8; 2048];
        ctl
          .send(&ControlMsg::new(0x0105, idx + 10, payload.clone()))
          .await?;
        let echo = ctl.recv().await?;
        assert_eq!(echo.req_id, idx + 10);
        assert_eq!(echo.payload, payload);
      }
      assert!(
        client.rekey_cnt() >= 2,
        "expected >= 2 client-initiated rekeys, got {}",
        client.rekey_cnt()
      );
      let _ = ctl.close().await;
      drop(ctl);
      drop(client);
      timeout(Duration::from_millis(500), srv_task)
        .await
        .expect("rekey mock must finish")
        .expect("rekey mock task");
    }
    // 3. Client-initiated rekey triggered by the elapsed-time threshold.
    {
      let listener = TcpListener::bind(core.clone(), SocketAddr::from(([127, 0, 0, 1], 0)))?;
      let addr = listener.local_addr()?;
      let hk = host_key.clone();
      let cp = client_key.public_key().clone();
      let srv_task = rt.spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept");
        let sess = MockSshServer::new(hk)
          .client_key(cp)
          .cipher(CipherKind::ChaCha20Poly1305)
          .accept(stream)
          .await
          .expect("mock accept");
        sess
          .serve_ctl(CtlEchoCfg::default())
          .await
          .expect("mock serve");
      });
      let target = insecure_target(addr.port());
      let mut auth = SshAuthConfig::default();
      auth.inline_key_li = vec![client_pem.clone()];
      auth.rekey_time_limit = Some(Duration::from_millis(1));
      let client = SshClient::connect(&target, &auth).await?;
      let chan = client.exec("msync --server /tmp/time-rekey").await?;
      let ctl =
        SshControlChannel::handshake(chan, PeerEndpoint::ssh(b"tester@127.0.0.1"), "msync".into())
          .await?;
      sleep(Duration::from_millis(20)).await;
      ctl
        .send(&ControlMsg::new(0x0105, 50, b"after-time-rekey".to_vec()))
        .await?;
      let echo = ctl.recv().await?;
      assert_eq!(echo.req_id, 50);
      assert_eq!(echo.payload, b"after-time-rekey");
      assert!(
        client.rekey_cnt() >= 1,
        "elapsed-time threshold did not trigger a rekey"
      );
      let _ = ctl.close().await;
      drop(ctl);
      drop(client);
      timeout(Duration::from_millis(500), srv_task)
        .await
        .expect("time-rekey mock must finish")
        .expect("time-rekey mock task");
    }

    // 4. Client-initiated rekey triggered while a concurrent reader already holds `rx`.
    {
      let listener = TcpListener::bind(core.clone(), SocketAddr::from(([127, 0, 0, 1], 0)))?;
      let addr = listener.local_addr()?;
      let hk = host_key.clone();
      let cp = client_key.public_key().clone();
      let srv_task = rt.spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept");
        let mut sess = MockSshServer::new(hk)
          .client_key(cp)
          .cipher(CipherKind::ChaCha20Poly1305)
          .accept(stream)
          .await
          .expect("mock accept");
        let open = sess.accept_channel_open().await.expect("open");
        let cmd = sess.accept_exec(open.local_id).await.expect("exec");
        assert_eq!(cmd, "msync --server /tmp/concurrent-rekey");
        sess.send_prelude(open.local_id).await.expect("prelude");
        let ctl = sess.into_ctl_channel(open.local_id, PeerEndpoint::ssh(b"concurrent"));
        let msg = ctl.recv().await.expect("srv recv");
        ctl
          .send(&ControlMsg::new(0x0106, msg.req_id, msg.payload))
          .await
          .expect("srv send");
        let _ = ctl.close().await;
      });

      let target = insecure_target(addr.port());
      let mut auth = SshAuthConfig::default();
      auth.inline_key_li = vec![client_pem.clone()];
      auth.rekey_time_limit = Some(Duration::from_millis(40));
      let client = SshClient::connect(&target, &auth).await?;
      let chan = client.exec("msync --server /tmp/concurrent-rekey").await?;
      let ctl = Rc::new(
        SshControlChannel::handshake(chan, PeerEndpoint::ssh(b"tester@127.0.0.1"), "msync".into())
          .await?,
      );
      let rx_ctl = Rc::clone(&ctl);
      let rx_task = rt.spawn(async move { rx_ctl.recv().await });
      // Wait past `rekey_time_limit` while `rx_task` is parked inside `recv()` holding `rx`.
      sleep(Duration::from_millis(60)).await;
      let payload = vec![b'R'; 1024];
      ctl
        .send(&ControlMsg::new(0x0105, 99, payload.clone()))
        .await?;
      let echo = rx_task.await.expect("rx task")?;
      assert_eq!(echo.req_id, 99);
      assert_eq!(echo.payload, payload);
      assert!(
        client.rekey_cnt() >= 1,
        "concurrent rx-locked rekey did not complete"
      );
      let _ = ctl.close().await;
      drop(ctl);
      drop(client);
      timeout(Duration::from_millis(500), srv_task)
        .await
        .expect("concurrent-rekey mock must finish")
        .expect("concurrent-rekey mock task");
    }

    // 5. Mid-session rekey under strict KEX must still tolerate SSH_MSG_IGNORE/DEBUG
    // (OpenSSH PROTOCOL §1.9 limits strict packet filtering to initial KEX, while
    // keeping sequence-number resets after NEWKEYS).
    {
      use mpath_ssh::test_util::{MockCipher, MockSshBuf, MockSshReader, derive_kex_bytes};
      use sha2::{Digest, Sha256};
      use signature::Signer as _;
      use ssh_encoding::Encode as _;
      use x25519_dalek::{PublicKey as X25519Public, StaticSecret};

      let listener = TcpListener::bind(core.clone(), SocketAddr::from(([127, 0, 0, 1], 0)))?;
      let addr = listener.local_addr()?;
      let hk = host_key.clone();
      let cp = client_key.public_key().clone();
      let srv_task = rt.spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept");
        let mut sess = MockSshServer::new(hk)
          .client_key(cp)
          .cipher(CipherKind::ChaCha20Poly1305)
          .strict_kex(true)
          .accept(stream)
          .await
          .expect("mock accept");
        let open = sess.accept_channel_open().await.expect("open");
        let _cmd = sess.accept_exec(open.local_id).await.expect("exec");
        sess.send_prelude(open.local_id).await.expect("prelude");

        let mut i_s = MockSshBuf::with_msg(20);
        i_s.raw(&[8u8; 16]);
        i_s.str("curve25519-sha256,kex-strict-s-v00@openssh.com");
        i_s.str("ssh-ed25519");
        i_s.str(CipherKind::ChaCha20Poly1305.name());
        i_s.str(CipherKind::ChaCha20Poly1305.name());
        i_s.str("hmac-sha2-256");
        i_s.str("hmac-sha2-256");
        i_s.str("none");
        i_s.str("none");
        i_s.str("");
        i_s.str("");
        i_s.bool(false);
        i_s.u32(0);
        let i_s = i_s.into_vec();
        sess.write_packet(&i_s).await.expect("kexinit");

        // Inject SSH_MSG_IGNORE after KEXINIT and before NEWKEYS during mid-session rekey.
        let mut ign = MockSshBuf::with_msg(2);
        ign.str("rekey-ignore");
        sess.write_packet(ign.as_slice()).await.expect("ignore");

        let i_c = loop {
          let pkt = sess.read_wire_packet().await.expect("read kexinit");
          if pkt.first().copied() == Some(20) {
            break pkt;
          }
          sess.pending.push_back(pkt);
        };
        let init = sess.read_wire_packet().await.expect("ecdh init");
        assert_eq!(init.first().copied(), Some(30));
        let q_c = MockSshReader::new(&init[1..]).bytes().expect("qc").to_vec();
        let eph_s = StaticSecret::from([21u8; 32]);
        let q_s = *X25519Public::from(&eph_s).as_bytes();
        let q_c_arr: [u8; 32] = q_c.as_slice().try_into().expect("qc32");
        let shared = eph_s.diffie_hellman(&X25519Public::from(q_c_arr));
        let mut k_mp = MockSshBuf::new();
        k_mp.mpint(shared.as_bytes());
        let k_s = sess.host_key.public_key().to_bytes().expect("ks");
        let mut hb = MockSshBuf::new();
        hb.str(&sess.v_c);
        hb.str(sess.v_s);
        hb.bytes(&i_c);
        hb.bytes(&i_s);
        hb.bytes(&k_s);
        hb.bytes(&q_c);
        hb.bytes(&q_s);
        hb.raw(k_mp.as_slice());
        let h: [u8; 32] = Sha256::digest(hb.as_slice()).into();
        let sig = sess.host_key.try_sign(&h).expect("sign");
        let mut sig_blob = Vec::new();
        sig.encode(&mut sig_blob).expect("encode sig");
        let mut reply = MockSshBuf::with_msg(31);
        reply.bytes(&k_s);
        reply.bytes(&q_s);
        reply.bytes(&sig_blob);
        sess.write_packet(reply.as_slice()).await.expect("reply");

        let mut dbg = MockSshBuf::with_msg(4);
        dbg.bool(false);
        dbg.str("rekey-debug");
        dbg.str("");
        sess.write_packet(dbg.as_slice()).await.expect("debug");

        sess.write_packet(&[21]).await.expect("newkeys");
        sess.tx_seq = 0;
        sess.out_cipher = MockCipher::from_kex(
          CipherKind::ChaCha20Poly1305,
          derive_kex_bytes(
            k_mp.as_slice(),
            &h,
            b'D',
            &sess.session_id,
            CipherKind::ChaCha20Poly1305.key_len(),
          ),
          derive_kex_bytes(k_mp.as_slice(), &h, b'B', &sess.session_id, 12)
            .try_into()
            .unwrap_or([0; 12]),
        );
        let nk = sess.read_wire_packet().await.expect("cli newkeys");
        assert_eq!(nk, [21]);
        sess.rx_seq = 0;
        sess.in_cipher = MockCipher::from_kex(
          CipherKind::ChaCha20Poly1305,
          derive_kex_bytes(
            k_mp.as_slice(),
            &h,
            b'C',
            &sess.session_id,
            CipherKind::ChaCha20Poly1305.key_len(),
          ),
          derive_kex_bytes(k_mp.as_slice(), &h, b'A', &sess.session_id, 12)
            .try_into()
            .unwrap_or([0; 12]),
        );

        let ctl = sess.into_ctl_channel(open.local_id, PeerEndpoint::ssh(b"strict-rekey"));
        let msg = ctl.recv().await.expect("srv recv after rekey");
        ctl
          .send(&ControlMsg::new(0x0106, msg.req_id, msg.payload))
          .await
          .expect("srv send after rekey");
        let _ = ctl.close().await;
      });

      let target = insecure_target(addr.port());
      let mut auth = SshAuthConfig::default();
      auth.inline_key_li = vec![client_pem.clone()];
      let client = SshClient::connect(&target, &auth).await?;
      let chan = client.exec("msync --server /tmp/rekey-ignore").await?;
      let ctl =
        SshControlChannel::handshake(chan, PeerEndpoint::ssh(b"tester@127.0.0.1"), "msync".into())
          .await?;
      ctl
        .send(&ControlMsg::new(0x0105, 77, b"after-rekey-ignore".to_vec()))
        .await?;
      let echo = ctl.recv().await?;
      assert_eq!(echo.req_id, 77);
      assert_eq!(echo.payload, b"after-rekey-ignore");
      assert!(client.rekey_cnt() >= 1);
      let _ = ctl.close().await;
      drop(ctl);
      drop(client);
      timeout(Duration::from_millis(500), srv_task)
        .await
        .expect("rekey-ignore mock must finish")
        .expect("rekey-ignore mock task");
    }
    OK
  })
}
