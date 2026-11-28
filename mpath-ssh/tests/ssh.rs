use std::{
  collections::VecDeque,
  env, fs,
  io::{self, Read, Write},
  net::{SocketAddr, TcpListener as StdTcpListener, TcpStream as StdTcpStream},
  path::PathBuf,
  process,
  rc::Rc,
  str,
  sync::mpsc::{self, Receiver, Sender},
  thread,
  time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use aok::{OK, Void};
use hmac::{Hmac, Mac};
use mpath_codec::{Decode, Encode as MpathCodecEncode, Reader, Writer};
use mpath_ctl::{ControlChannel, ControlMsg, EndpointKind, PeerEndpoint};
use mpath_ssh::{
  CipherKind, Error, HostKeyPolicy, RemoteSpec, RequestTty, SshAuthConfig, SshClient,
  SshControlChannel, SshTarget, StdioControlChannel, parse_remote_spec, verify_known_host,
};
use qio::{
  Runtime,
  buf::{AsyncReadRent, WriteRentExt},
  net::current_net_core,
  spawn_local,
  sync::Mutex,
  tcp::{OwnedReadHalf, OwnedWriteHalf, TcpListener, TcpStream},
  time::{sleep, timeout},
};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use signature::Signer;
use ssh_encoding::{
  Encode, LineEnding,
  base64::{Base64, Encoding},
};
use ssh_key::{PrivateKey, private::Ed25519Keypair, rand_core::OsRng};
use x25519_dalek::{PublicKey as X25519Public, StaticSecret};

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

fn temp_path(tag: &str) -> PathBuf {
  let nanos = SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map_or(0, |d| d.as_nanos());
  env::temp_dir().join(format!("mpath-ssh-{tag}-{}-{nanos}", process::id()))
}

struct MockSshBuf(Vec<u8>);

impl MockSshBuf {
  fn with_msg(t: u8) -> Self {
    Self(vec![t])
  }
  fn bool(&mut self, v: bool) {
    self.0.push(u8::from(v));
  }
  fn u32(&mut self, v: u32) {
    self.0.extend_from_slice(&v.to_be_bytes());
  }
  fn bytes(&mut self, v: &[u8]) {
    self.u32(v.len() as u32);
    self.0.extend_from_slice(v);
  }
  fn str(&mut self, v: &str) {
    self.bytes(v.as_bytes());
  }
  fn mpint(&mut self, raw: &[u8]) {
    let trimmed = match raw.iter().position(|&b| b != 0) {
      Some(i) => &raw[i..],
      None => &[],
    };
    if trimmed.is_empty() {
      self.u32(0);
    } else if trimmed[0] & 0x80 != 0 {
      self.u32((trimmed.len() + 1) as u32);
      self.0.push(0);
      self.0.extend_from_slice(trimmed);
    } else {
      self.bytes(trimmed);
    }
  }
}

struct MockReader<'a>(&'a [u8]);

impl<'a> MockReader<'a> {
  fn take(&mut self, n: usize) -> &'a [u8] {
    let (a, b) = self.0.split_at(n);
    self.0 = b;
    a
  }
  fn u8(&mut self) -> u8 {
    self.take(1)[0]
  }
  fn bool(&mut self) -> bool {
    self.u8() != 0
  }
  fn u32(&mut self) -> u32 {
    let b = self.take(4);
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
  }
  fn bytes(&mut self) -> &'a [u8] {
    let n = self.u32() as usize;
    self.take(n)
  }
  fn str(&mut self) -> &'a str {
    str::from_utf8(self.bytes()).expect("utf8")
  }
}

struct MockCipher {
  kind: CipherKind,
  key: Vec<u8>,
  iv: [u8; 12],
}

impl MockCipher {
  fn none() -> Self {
    Self {
      kind: CipherKind::None,
      key: Vec::new(),
      iv: [0; 12],
    }
  }

  fn bump_iv(&mut self) {
    let c = u64::from_be_bytes(self.iv[4..12].try_into().expect("iv"));
    self.iv[4..12].copy_from_slice(&c.wrapping_add(1).to_be_bytes());
  }

  fn seal(&mut self, seq: u32, payload: &[u8]) -> Vec<u8> {
    use aes_gcm::{
      Aes256Gcm,
      aead::{AeadInPlace, KeyInit},
    };
    use chacha20::{
      ChaCha20, Key as ChaChaKey, Nonce as ChaChaNonce,
      cipher::{KeyIvInit, StreamCipher, StreamCipherSeek},
    };
    use poly1305::{Key as PolyKey, Poly1305};

    let align = self.kind.block_size();
    let unpadded = if self.kind.tag_len() == 0 {
      4 + 1 + payload.len()
    } else {
      1 + payload.len()
    };
    let mut pad_len = align - (unpadded % align);
    if pad_len < 4 {
      pad_len += align;
    }
    let body_len = 1 + payload.len() + pad_len;
    let mut pkt = Vec::with_capacity(4 + body_len + self.kind.tag_len());
    pkt.extend_from_slice(&(body_len as u32).to_be_bytes());
    pkt.push(pad_len as u8);
    pkt.extend_from_slice(payload);
    pkt.resize(4 + body_len, 0x55);

    match self.kind {
      CipherKind::None => pkt,
      CipherKind::ChaCha20Poly1305 => {
        let mut nonce = [0u8; 12];
        nonce[8..12].copy_from_slice(&seq.to_be_bytes());
        let (len_part, body_part) = pkt.split_at_mut(4);
        ChaCha20::new(
          ChaChaKey::from_slice(&self.key[32..64]),
          ChaChaNonce::from_slice(&nonce),
        )
        .apply_keystream(len_part);
        let mut main = ChaCha20::new(
          ChaChaKey::from_slice(&self.key[..32]),
          ChaChaNonce::from_slice(&nonce),
        );
        let mut otk = PolyKey::default();
        main.apply_keystream(&mut otk);
        main.seek(64);
        main.apply_keystream(body_part);
        let tag = Poly1305::new(&otk).compute_unpadded(&pkt);
        pkt.extend_from_slice(tag.as_slice());
        pkt
      }
      CipherKind::Aes256Gcm => {
        let nonce = self.iv;
        self.bump_iv();
        let cipher = Aes256Gcm::new_from_slice(&self.key[..32]).expect("aes key");
        let (aad, body) = pkt.split_at_mut(4);
        let tag = cipher
          .encrypt_in_place_detached((&nonce).into(), aad, body)
          .expect("gcm");
        pkt.extend_from_slice(tag.as_slice());
        pkt
      }
      CipherKind::Aes128Gcm => unreachable!(),
    }
  }

  async fn read_pkt(&mut self, rd: &mut OwnedReadHalf, stash: &mut Vec<u8>, seq: u32) -> Vec<u8> {
    use aes_gcm::{
      Aes256Gcm,
      aead::{AeadInPlace, KeyInit},
    };
    use chacha20::{
      ChaCha20, Key as ChaChaKey, Nonce as ChaChaNonce,
      cipher::{KeyIvInit, StreamCipher, StreamCipherSeek},
    };
    use poly1305::{Key as PolyKey, Poly1305};

    while stash.len() < 4 {
      let (r, b) = rd.read(Vec::with_capacity(4096)).await;
      let n = r.expect("read");
      assert!(n > 0);
      stash.extend_from_slice(&b[..n]);
    }
    let mut len_arr: [u8; 4] = stash[..4].try_into().expect("len");
    if self.kind == CipherKind::ChaCha20Poly1305 {
      let mut nonce = [0u8; 12];
      nonce[8..12].copy_from_slice(&seq.to_be_bytes());
      ChaCha20::new(
        ChaChaKey::from_slice(&self.key[32..64]),
        ChaChaNonce::from_slice(&nonce),
      )
      .apply_keystream(&mut len_arr);
    }
    let body_len = u32::from_be_bytes(len_arr) as usize;
    let total = 4 + body_len + self.kind.tag_len();
    while stash.len() < total {
      let (r, b) = rd.read(Vec::with_capacity(4096)).await;
      let n = r.expect("read body");
      assert!(n > 0);
      stash.extend_from_slice(&b[..n]);
    }
    let mut frame: Vec<u8> = stash.drain(..total).collect();
    let body_end = 4 + body_len;
    match self.kind {
      CipherKind::None => {}
      CipherKind::ChaCha20Poly1305 => {
        let mut nonce = [0u8; 12];
        nonce[8..12].copy_from_slice(&seq.to_be_bytes());
        let mut main = ChaCha20::new(
          ChaChaKey::from_slice(&self.key[..32]),
          ChaChaNonce::from_slice(&nonce),
        );
        let mut otk = PolyKey::default();
        main.apply_keystream(&mut otk);
        let expect = Poly1305::new(&otk).compute_unpadded(&frame[..body_end]);
        assert_eq!(expect.as_slice(), &frame[body_end..]);
        main.seek(64);
        main.apply_keystream(&mut frame[4..body_end]);
      }
      CipherKind::Aes256Gcm => {
        let nonce = self.iv;
        self.bump_iv();
        let cipher = Aes256Gcm::new_from_slice(&self.key[..32]).expect("aes");
        let (msg, tag) = frame.split_at_mut(body_end);
        let (aad, body) = msg.split_at_mut(4);
        let tag_arr: [u8; 16] = tag.try_into().expect("tag");
        cipher
          .decrypt_in_place_detached((&nonce).into(), aad, body, (&tag_arr).into())
          .expect("gcm verify");
      }
      CipherKind::Aes128Gcm => unreachable!(),
    }
    let pad_len = usize::from(frame[4]);
    frame[5..body_end - pad_len].to_vec()
  }
}

fn derive_kex_bytes(k_mpint: &[u8], h: &[u8; 32], letter: u8, sid: &[u8], len: usize) -> Vec<u8> {
  if len == 0 {
    return Vec::new();
  }
  let mut out = Vec::new();
  let mut d = Sha256::new();
  d.update(k_mpint);
  d.update(h);
  d.update([letter]);
  d.update(sid);
  out.extend_from_slice(&d.finalize());
  while out.len() < len {
    let mut e = Sha256::new();
    e.update(k_mpint);
    e.update(h);
    e.update(&out);
    out.extend_from_slice(&e.finalize());
  }
  out.truncate(len);
  out
}

async fn run_mock_ssh_server(
  stream: TcpStream,
  cipher_kind: CipherKind,
  host_key: PrivateKey,
  expect_client_pub: ssh_key::PublicKey,
  missing_cmd: bool,
) -> Void {
  let (mut rd, mut wr) = stream.into_split();
  let v_s = "SSH-2.0-mock_server_1.0";
  let (res, _) = wr.write_all(format!("{v_s}\r\n").into_bytes()).await;
  res?;

  let mut stash = Vec::new();
  let v_c = loop {
    if let Some(pos) = stash.iter().position(|&b| b == b'\n') {
      let line: Vec<u8> = stash.drain(..=pos).collect();
      let s = str::from_utf8(&line)?;
      break s.trim_end_matches(&['\r', '\n'][..]).to_string();
    }
    let (r, b) = rd.read(Vec::with_capacity(1024)).await;
    let n = r?;
    stash.extend_from_slice(&b[..n]);
  };

  let mut in_cipher = MockCipher::none();
  let mut out_cipher = MockCipher::none();
  let mut rx_seq = 0u32;
  let mut tx_seq = 0u32;

  let mut i_s = MockSshBuf::with_msg(20);
  i_s.0.extend_from_slice(&[7u8; 16]);
  i_s.str("curve25519-sha256,kex-strict-s-v00@openssh.com");
  i_s.str("ssh-ed25519");
  i_s.str(cipher_kind.name());
  i_s.str(cipher_kind.name());
  i_s.str("hmac-sha2-256");
  i_s.str("hmac-sha2-256");
  i_s.str("none");
  i_s.str("none");
  i_s.str("");
  i_s.str("");
  i_s.bool(false);
  i_s.u32(0);

  let (res, _) = wr.write_all(out_cipher.seal(tx_seq, &i_s.0)).await;
  res?;
  tx_seq += 1;

  let i_c = in_cipher.read_pkt(&mut rd, &mut stash, rx_seq).await;
  rx_seq += 1;
  assert_eq!(i_c[0], 20);

  let init_pkt = in_cipher.read_pkt(&mut rd, &mut stash, rx_seq).await;
  rx_seq += 1;
  assert_eq!(init_pkt[0], 30);
  let q_c = MockReader(&init_pkt[1..]).bytes().to_vec();

  let eph_s = StaticSecret::from([9u8; 32]);
  let q_s = *X25519Public::from(&eph_s).as_bytes();
  let shared = eph_s.diffie_hellman(&X25519Public::from(<[u8; 32]>::try_from(q_c.as_slice())?));
  let mut k_mp = MockSshBuf(Vec::new());
  k_mp.mpint(shared.as_bytes());

  let k_s = host_key.public_key().to_bytes()?;
  let mut hb = MockSshBuf(Vec::new());
  hb.str(&v_c);
  hb.str(v_s);
  hb.bytes(&i_c);
  hb.bytes(&i_s.0);
  hb.bytes(&k_s);
  hb.bytes(&q_c);
  hb.bytes(&q_s);
  hb.0.extend_from_slice(&k_mp.0);
  let h: [u8; 32] = Sha256::digest(&hb.0).into();
  let sig = host_key.try_sign(&h)?;
  let mut sig_blob = Vec::new();
  sig.encode(&mut sig_blob)?;

  let mut reply = MockSshBuf::with_msg(31);
  reply.bytes(&k_s);
  reply.bytes(&q_s);
  reply.bytes(&sig_blob);
  let (res, _) = wr.write_all(out_cipher.seal(tx_seq, &reply.0)).await;
  res?;
  tx_seq += 1;

  let (res, _) = wr.write_all(out_cipher.seal(tx_seq, &[21])).await;
  res?;
  tx_seq = 0;

  let nk = in_cipher.read_pkt(&mut rd, &mut stash, rx_seq).await;
  assert_eq!(nk, [21]);
  rx_seq = 0;

  out_cipher = MockCipher {
    kind: cipher_kind,
    key: derive_kex_bytes(&k_mp.0, &h, b'D', &h, cipher_kind.key_len()),
    iv: derive_kex_bytes(&k_mp.0, &h, b'B', &h, 12)
      .try_into()
      .unwrap_or([0; 12]),
  };
  in_cipher = MockCipher {
    kind: cipher_kind,
    key: derive_kex_bytes(&k_mp.0, &h, b'C', &h, cipher_kind.key_len()),
    iv: derive_kex_bytes(&k_mp.0, &h, b'A', &h, 12)
      .try_into()
      .unwrap_or([0; 12]),
  };

  // Service request -> accept.
  let sreq = in_cipher.read_pkt(&mut rd, &mut stash, rx_seq).await;
  rx_seq += 1;
  assert_eq!(sreq[0], 5);
  let mut acc = MockSshBuf::with_msg(6);
  acc.str("ssh-userauth");
  let (res, _) = wr.write_all(out_cipher.seal(tx_seq, &acc.0)).await;
  res?;
  tx_seq += 1;

  // Userauth probe (has_sig=false) -> PK_OK, then signed auth -> SUCCESS.
  let pk1 = in_cipher.read_pkt(&mut rd, &mut stash, rx_seq).await;
  rx_seq += 1;
  assert_eq!(pk1[0], 50);
  let mut pr1 = MockReader(&pk1[1..]);
  let _user = pr1.str();
  let _svc = pr1.str();
  let _meth = pr1.str();
  let has_sig = pr1.bool();
  let alg = pr1.str();
  let blob = pr1.bytes();
  assert!(!has_sig);
  assert_eq!(blob, expect_client_pub.to_bytes()?);

  let mut ok_pkt = MockSshBuf::with_msg(60);
  ok_pkt.str(alg);
  ok_pkt.bytes(blob);
  let (res, _) = wr.write_all(out_cipher.seal(tx_seq, &ok_pkt.0)).await;
  res?;
  tx_seq += 1;

  let pk2 = in_cipher.read_pkt(&mut rd, &mut stash, rx_seq).await;
  rx_seq += 1;
  assert_eq!(pk2[0], 50);
  let (res, _) = wr.write_all(out_cipher.seal(tx_seq, &[52])).await;
  res?;
  tx_seq += 1;

  // Channel open ("session").
  let open = in_cipher.read_pkt(&mut rd, &mut stash, rx_seq).await;
  rx_seq += 1;
  assert_eq!(open[0], 90);
  let mut or = MockReader(&open[1..]);
  let _ctype = or.str();
  let cli_chan = or.u32();
  let mut conf = MockSshBuf::with_msg(91);
  conf.u32(cli_chan);
  conf.u32(77);
  conf.u32(256 * 1024);
  conf.u32(32 * 1024);
  let (res, _) = wr.write_all(out_cipher.seal(tx_seq, &conf.0)).await;
  res?;
  tx_seq += 1;

  // Channel exec request.
  let exec = in_cipher.read_pkt(&mut rd, &mut stash, rx_seq).await;
  rx_seq += 1;
  assert_eq!(exec[0], 98);
  let mut succ = MockSshBuf::with_msg(99);
  succ.u32(cli_chan);
  let (res, _) = wr.write_all(out_cipher.seal(tx_seq, &succ.0)).await;
  res?;
  tx_seq += 1;

  if missing_cmd {
    let mut err_data = MockSshBuf::with_msg(95);
    err_data.u32(cli_chan);
    err_data.u32(1);
    err_data.bytes(b"sh: msync: not found\n");
    let (res, _) = wr.write_all(out_cipher.seal(tx_seq, &err_data.0)).await;
    res?;
    tx_seq += 1;

    let mut exit_req = MockSshBuf::with_msg(98);
    exit_req.u32(cli_chan);
    exit_req.str("exit-status");
    exit_req.bool(false);
    exit_req.u32(127);
    let (res, _) = wr.write_all(out_cipher.seal(tx_seq, &exit_req.0)).await;
    res?;
    tx_seq += 1;

    let mut eof = MockSshBuf::with_msg(96);
    eof.u32(cli_chan);
    let (res, _) = wr.write_all(out_cipher.seal(tx_seq, &eof.0)).await;
    res?;
    let _ = tx_seq;
    return OK;
  }

  // Send prelude `MPCTL1\n` + wait for client ControlMsg -> echo modified ControlMsg back.
  let mut pre = MockSshBuf::with_msg(94);
  pre.u32(cli_chan);
  pre.bytes(mpath_ssh::CTL_PRELUDE);
  let (res, _) = wr.write_all(out_cipher.seal(tx_seq, &pre.0)).await;
  res?;
  tx_seq += 1;

  let client_data = in_cipher.read_pkt(&mut rd, &mut stash, rx_seq).await;
  rx_seq += 1;
  assert_eq!(client_data[0], 94);
  let mut dr = MockReader(&client_data[1..]);
  let _sid = dr.u32();
  let frame = dr.bytes();
  let msg_len = u32::from_be_bytes(frame[..4].try_into()?) as usize;
  let mut r = Reader::new(&frame[4..4 + msg_len]);
  let decoded = Decode::decode(&mut r)?;
  let msg: ControlMsg = decoded;
  assert_eq!(msg.kind, 0x0105);

  let reply_msg = ControlMsg::new(0x0106, msg.req_id, b"ssh-ctl-pong".to_vec());
  let mut scratch = [0u8; 256];
  let n = {
    let mut w = Writer::new(&mut scratch);
    MpathCodecEncode::encode(&reply_msg, &mut w)?;
    w.position()
  };
  let mut framed = Vec::with_capacity(4 + n);
  framed.extend_from_slice(&(n as u32).to_be_bytes());
  framed.extend_from_slice(&scratch[..n]);

  let mut srv_data = MockSshBuf::with_msg(94);
  srv_data.u32(cli_chan);
  srv_data.bytes(&framed);
  let (res, _) = wr.write_all(out_cipher.seal(tx_seq, &srv_data.0)).await;
  res?;
  let _ = rx_seq;
  OK
}

#[test]
fn config_and_remote_spec_parsing() -> Void {
  assert_eq!(
    parse_remote_spec("alice@198.51.100.2:/srv/data"),
    RemoteSpec::Remote {
      user: Some("alice".into()),
      host: "198.51.100.2".into(),
      port: None,
      path: "/srv/data".into(),
    }
  );
  assert_eq!(
    parse_remote_spec("[2001:db8::1]:~/backups"),
    RemoteSpec::Remote {
      user: None,
      host: "2001:db8::1".into(),
      port: None,
      path: "~/backups".into(),
    }
  );
  assert!(matches!(
    parse_remote_spec("./local/dir"),
    RemoteSpec::Local(_)
  ));
  assert!(matches!(
    parse_remote_spec("C:\\work\\file"),
    RemoteSpec::Local(_)
  ));

  let rules = mpath_ssh::parse_ssh_config(
    r#"
User global_user
Host sea* !sea-bad
  HostName 39.99.138.87
  User deploy
  Port 2222
  StrictHostKeyChecking accept-new
  RequestTTY yes
Host tty-force
  RequestTTY force
Host tty-no
  RequestTTY no
Match host * exec "true"
  StrictHostKeyChecking no
  User poisoned
"#,
  );
  let t1 = SshTarget::resolve_with_rules("sea-1", None, None, None, None, &rules);
  assert_eq!(t1.hostname, "39.99.138.87");
  assert_eq!(t1.user, "deploy");
  assert_eq!(t1.port, 2222);
  assert_eq!(t1.host_key_policy, HostKeyPolicy::AcceptNew);
  assert_eq!(t1.request_tty, RequestTty::Yes);
  let t2 = SshTarget::resolve_with_rules("sea-bad", Some("z"), None, None, None, &rules);
  assert_eq!(t2.hostname, "sea-bad");
  assert_eq!(t2.user, "z");
  assert_eq!(t2.port, 22);
  assert_eq!(t2.request_tty, RequestTty::Auto);
  let t_force = SshTarget::resolve_with_rules("tty-force", None, None, None, None, &rules);
  assert_eq!(t_force.request_tty, RequestTty::Force);
  let t_no = SshTarget::resolve_with_rules("tty-no", None, None, None, None, &rules);
  assert_eq!(t_no.request_tty, RequestTty::No);
  let t3 = SshTarget::resolve_with_rules("other.host", None, None, None, None, &rules);
  assert_eq!(t3.user, "global_user");
  assert!(t3.proxy_jump_li.is_empty());

  // Verify recursive Include expansion, first-match-wins precedence, and ProxyJump parsing.
  let cfg_dir = temp_path("ssh-include");
  let sub_dir = cfg_dir.join("ssh");
  fs::create_dir_all(&sub_dir)?;
  fs::write(
    sub_dir.join("hosts"),
    "Host sea\n  HostName 39.99.138.87\n  User root\nHost 6t\n  HostName 100.102.111.50\n  ProxyJump n1\nHost jump2\n  HostName 10.0.0.5\n  ProxyJump u1@bastion1:2222, [2001:db8::9]:2200\n",
  )?;
  let main_cfg = format!("Include {}/*\nHost *\n  User fallback\n", sub_dir.display());
  let inc_rules = mpath_ssh::parse_ssh_config_in_dir(&main_cfg, Some(&cfg_dir));
  let t_6t = SshTarget::resolve_with_rules("6t", None, None, None, None, &inc_rules);
  assert_eq!(t_6t.hostname, "100.102.111.50");
  assert_eq!(t_6t.user, "fallback");
  assert_eq!(t_6t.proxy_jump_li, vec!["n1".to_string()]);
  let t_j2 = SshTarget::resolve_with_rules("jump2", None, None, None, None, &inc_rules);
  assert_eq!(
    t_j2.proxy_jump_li,
    vec![
      "u1@bastion1:2222".to_string(),
      "[2001:db8::9]:2200".to_string()
    ]
  );
  assert_eq!(
    mpath_ssh::parse_jump_spec("u1@bastion1:2222"),
    (Some("u1".to_string()), "bastion1".to_string(), Some(2222))
  );
  assert_eq!(
    mpath_ssh::parse_jump_spec("[2001:db8::9]:2200"),
    (None, "2001:db8::9".to_string(), Some(2200))
  );
  let _ = fs::remove_dir_all(&cfg_dir);
  OK
}

#[test]
fn known_hosts_hashed_and_accept_new() -> Void {
  let kp = PrivateKey::from(Ed25519Keypair::from_seed(&[3u8; 32]));
  let kh = temp_path("known_hosts");
  // First connect under AcceptNew writes known_hosts entry.
  verify_known_host(
    "host-a.example",
    2222,
    kp.public_key(),
    Some(&kh),
    HostKeyPolicy::AcceptNew,
  )?;
  // Strict succeeds on saved key.
  verify_known_host(
    "host-a.example",
    2222,
    kp.public_key(),
    Some(&kh),
    HostKeyPolicy::Strict,
  )?;
  // Mismatched key rejects cleanly.
  let wrong = PrivateKey::from(Ed25519Keypair::from_seed(&[4u8; 32]));
  let err = verify_known_host(
    "host-a.example",
    2222,
    wrong.public_key(),
    Some(&kh),
    HostKeyPolicy::Strict,
  )
  .expect_err("mismatch must fail");
  assert!(matches!(err, Error::HostKeyMismatch { .. }));

  // Verify OpenSSH `|1|salt|hmac` hashed host verification.
  let salt = b"0123456789abcdefghij";
  let mut mac = <Hmac<Sha1>>::new_from_slice(salt).expect("hmac");
  mac.update(b"hashed.example");
  let digest = mac.finalize().into_bytes();
  let salt_b64 = Base64::encode_string(salt);
  let hash_b64 = Base64::encode_string(&digest);
  let mut f = fs::OpenOptions::new().append(true).open(&kh)?;
  writeln!(
    f,
    "|1|{salt_b64}|{hash_b64} {}",
    kp.public_key().to_openssh()?
  )?;
  verify_known_host(
    "hashed.example",
    22,
    kp.public_key(),
    Some(&kh),
    HostKeyPolicy::Strict,
  )?;
  // Bare hashed port-22 entry must NOT match a non-22 port.
  let port_err = verify_known_host(
    "hashed.example",
    2222,
    kp.public_key(),
    Some(&kh),
    HostKeyPolicy::Strict,
  )
  .expect_err("bare hashed host must not match port 2222");
  assert!(matches!(port_err, Error::HostKeyUnknown { .. }));
  // Hostnames with whitespace/newlines must be rejected before known_hosts mutation.
  let bad_host = verify_known_host(
    "bad host\n127.0.0.1",
    22,
    kp.public_key(),
    Some(&kh),
    HostKeyPolicy::AcceptNew,
  )
  .expect_err("whitespace host must be rejected");
  assert!(matches!(bad_host, Error::Protocol(_)));
  let _ = fs::remove_file(&kh);
  OK
}

#[test]
fn mock_ssh_kex_both_ciphers_ctl_and_exit_127() -> Void {
  let rt = Runtime::new()?;
  rt.block_on(async {
    let host_key = PrivateKey::from(Ed25519Keypair::from_seed(&[11u8; 32]));
    let client_key = PrivateKey::from(Ed25519Keypair::from_seed(&[22u8; 32]));
    let client_pem = client_key.to_openssh(LineEnding::LF)?.to_string();
    let core = current_net_core();

    for (cipher_kind, missing_cmd) in [
      (CipherKind::ChaCha20Poly1305, false),
      (CipherKind::Aes256Gcm, false),
      (CipherKind::ChaCha20Poly1305, true),
    ] {
      let listener = TcpListener::bind(core.clone(), SocketAddr::from(([127, 0, 0, 1], 0)))?;
      let addr = listener.local_addr()?;
      let hk = host_key.clone();
      let cp = client_key.public_key().clone();
      let srv_task = rt.spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept");
        let _ = run_mock_ssh_server(stream, cipher_kind, hk, cp, missing_cmd).await;
      });

      let target = SshTarget {
        host: "127.0.0.1".into(),
        hostname: "127.0.0.1".into(),
        port: addr.port(),
        user: "tester".into(),
        identity_li: Vec::new(),
        host_key_policy: HostKeyPolicy::Insecure,
        known_hosts_path: None,
        proxy_jump_li: Vec::new(),
        request_tty: RequestTty::Auto,
      };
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

    // Also verify StdioControlChannel over TCP pipes.
    let std_listener = StdTcpListener::bind("127.0.0.1:0")?;
    let p_addr = std_listener.local_addr()?;
    let cli_sock = StdTcpStream::connect(p_addr)?;
    let (mut srv_sock, _) = std_listener.accept()?;
    let mut prelude = [0u8; 7];
    let rd_sock = cli_sock.try_clone()?;
    let wr_sock = cli_sock;
    let stdio_ctl = StdioControlChannel::from_pipes(PeerEndpoint::ssh(b"pipe"), rd_sock, wr_sock)?;
    srv_sock.read_exact(&mut prelude)?;
    assert_eq!(&prelude, mpath_ssh::CTL_PRELUDE);
    let msg = ControlMsg::new(0x0101, 42, b"stdio".to_vec());
    stdio_ctl.send(&msg).await?;
    let mut lb = [0u8; 4];
    srv_sock.read_exact(&mut lb)?;
    let flen = u32::from_be_bytes(lb) as usize;
    let mut fbody = vec![0u8; flen];
    srv_sock.read_exact(&mut fbody)?;
    srv_sock.write_all(&lb)?;
    srv_sock.write_all(&fbody)?;
    let got = stdio_ctl.recv().await?;
    assert_eq!(got, msg);
    OK
  })
}

/// `close` must return without joining a writer parked in `write_all`; the
/// detached thread can only exit after the blocked write finally returns.
#[test]
fn stdio_pipe_close_does_not_join_stuck_writer() -> Void {
  let rt = Runtime::new()?;
  rt.block_on(async {
    let (entered_tx, entered_rx) = mpsc::channel();
    let (gate_tx, gate_rx) = mpsc::channel();
    let (closed_tx, closed_rx) = mpsc::channel();
    let writer = GateWriter {
      seen_prelude: false,
      gate_open: false,
      entered_tx,
      gate_rx,
      closed_tx,
    };
    let ctl = StdioControlChannel::from_pipes(PeerEndpoint::ssh(b"close"), io::empty(), writer)?;
    for req_id in 0..64u32 {
      ctl
        .send(&ControlMsg::new(0x0101, req_id, b"payload".to_vec()))
        .await?;
    }
    entered_rx
      .recv_timeout(Duration::from_secs(2))
      .expect("writer never entered write_all");

    let started = Instant::now();
    let res = timeout(Duration::from_secs(1), ctl.close()).await;
    let waited = started.elapsed();
    let _ = gate_tx.send(());
    res.expect("close must not wait for a writer stuck in write_all")?;
    assert!(
      waited < Duration::from_millis(500),
      "close must be non-blocking (took {waited:?})"
    );
    closed_rx
      .recv_timeout(Duration::from_secs(2))
      .expect("writer thread must exit after the blocked write returns");
    drop(ctl);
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

    let target = SshTarget {
      host: "127.0.0.1".into(),
      hostname: "127.0.0.1".into(),
      port: addr.port(),
      user: "tester".into(),
      identity_li: Vec::new(),
      host_key_policy: HostKeyPolicy::Insecure,
      known_hosts_path: None,
      proxy_jump_li: Vec::new(),
      request_tty: RequestTty::Auto,
    };
    let auth = SshAuthConfig::default();
    let err = match SshClient::connect(&target, &auth).await {
      Ok(_) => panic!("pre-NEWKEYS SSH_MSG_IGNORE must fail"),
      Err(e) => e,
    };
    assert!(matches!(err, Error::Protocol(_)), "unexpected err: {err:?}");
    let _ = srv_task.await;

    // 2. Host alias resolving to a hostname with conflicting key in known_hosts must fail.
    let kh = temp_path("alias-known-hosts");
    let right_host = PrivateKey::from(Ed25519Keypair::from_seed(&[31u8; 32]));
    let other_host = PrivateKey::from(Ed25519Keypair::from_seed(&[32u8; 32]));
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
    let client_key = PrivateKey::from(Ed25519Keypair::from_seed(&[33u8; 32]));
    let hk2 = right_host.clone();
    let cp2 = client_key.public_key().clone();
    let srv_task2 = rt.spawn(async move {
      let (stream, _) = listener2.accept().await.expect("accept");
      let _ = run_mock_ssh_server(stream, CipherKind::ChaCha20Poly1305, hk2, cp2, false).await;
    });
    let alias_target = SshTarget {
      host: "fresh-alias.example".into(),
      hostname: "127.0.0.1".into(),
      port: addr2.port(),
      user: "tester".into(),
      identity_li: Vec::new(),
      host_key_policy: HostKeyPolicy::AcceptNew,
      known_hosts_path: Some(kh.clone()),
      proxy_jump_li: Vec::new(),
      request_tty: RequestTty::Auto,
    };
    let alias_err = match SshClient::connect(&alias_target, &auth).await {
      Ok(_) => panic!("alias resolving to mismatched known hostname must fail"),
      Err(e) => e,
    };
    assert!(matches!(alias_err, Error::HostKeyMismatch { .. }));
    let _ = srv_task2.await;
    let _ = fs::remove_file(&kh);
    OK
  })
}

#[test]
fn known_hosts_multi_algorithm_and_revoked_marker() -> Void {
  use ssh_key::{Algorithm, EcdsaCurve};

  let kh = temp_path("multi-algo-known-hosts");
  let ed_ok = PrivateKey::from(Ed25519Keypair::from_seed(&[41u8; 32]));
  let ed_bad = PrivateKey::from(Ed25519Keypair::from_seed(&[42u8; 32]));
  let ed_revoked = PrivateKey::from(Ed25519Keypair::from_seed(&[43u8; 32]));
  let ecdsa_other = PrivateKey::random(
    &mut OsRng,
    Algorithm::Ecdsa {
      curve: EcdsaCurve::NistP256,
    },
  )?;

  fs::write(
    &kh,
    format!(
      "multi.example {}\n\
       multi.example {}\n\
       @revoked multi.example {}\n",
      ecdsa_other.public_key().to_openssh()?,
      ed_ok.public_key().to_openssh()?,
      ed_revoked.public_key().to_openssh()?,
    ),
  )?;

  // Matching ed25519 succeeds even when ECDSA and another key's @revoked line are present.
  verify_known_host(
    "multi.example",
    22,
    ed_ok.public_key(),
    Some(&kh),
    HostKeyPolicy::Strict,
  )?;

  // Same algorithm (ed25519) with wrong key still fails with HostKeyMismatch.
  let bad_err = verify_known_host(
    "multi.example",
    22,
    ed_bad.public_key(),
    Some(&kh),
    HostKeyPolicy::Strict,
  )
  .expect_err("wrong key of matching algorithm must fail");
  assert!(matches!(bad_err, Error::HostKeyMismatch { .. }));

  // Presenting the explicitly @revoked key must fail with HostKeyMismatch.
  let rev_err = verify_known_host(
    "multi.example",
    22,
    ed_revoked.public_key(),
    Some(&kh),
    HostKeyPolicy::Strict,
  )
  .expect_err("revoked key must fail");
  assert!(matches!(rev_err, Error::HostKeyMismatch { .. }));

  // Under AcceptNew, presenting an unfamiliar algorithm for a known host must fail with
  // HostKeyMismatch instead of trusting and appending a downgrade key.
  let downgrade_kh = temp_path("downgrade-known-hosts");
  fs::write(
    &downgrade_kh,
    format!("downgrade.example {}\n", ed_ok.public_key().to_openssh()?),
  )?;
  let downgrade_err = verify_known_host(
    "downgrade.example",
    22,
    ecdsa_other.public_key(),
    Some(&downgrade_kh),
    HostKeyPolicy::AcceptNew,
  )
  .expect_err("different host key algorithm under AcceptNew must fail");
  assert!(matches!(downgrade_err, Error::HostKeyMismatch { .. }));
  let _ = fs::remove_file(&downgrade_kh);

  let _ = fs::remove_file(&kh);
  OK
}

fn encode_ctl_msg_frame(msg: &ControlMsg) -> Result<Vec<u8>, aok::Error> {
  let mut scratch = vec![0u8; msg.payload.len() + 64];
  let n = {
    let mut w = Writer::new(&mut scratch);
    MpathCodecEncode::encode(msg, &mut w)?;
    w.position()
  };
  let mut framed = Vec::with_capacity(4 + n);
  framed.extend_from_slice(&(n as u32).to_be_bytes());
  framed.extend_from_slice(&scratch[..n]);
  Ok(framed)
}

struct MockSrvSession {
  v_c: String,
  v_s: &'static str,
  session_id: Vec<u8>,
  cipher_kind: CipherKind,
  host_key: PrivateKey,
  in_cipher: MockCipher,
  out_cipher: MockCipher,
  rx_seq: u32,
  tx_seq: u32,
  stash: Vec<u8>,
  /// Packets that arrived while a key exchange was running; replay first.
  pending: VecDeque<Vec<u8>>,
}

impl MockSrvSession {
  fn build_kex_init(cipher_kind: CipherKind, strict: bool) -> Vec<u8> {
    let mut i_s = MockSshBuf::with_msg(20);
    i_s.0.extend_from_slice(&[7u8; 16]);
    if strict {
      i_s.str("curve25519-sha256,kex-strict-s-v00@openssh.com");
    } else {
      i_s.str("curve25519-sha256");
    }
    i_s.str("ssh-ed25519");
    i_s.str(cipher_kind.name());
    i_s.str(cipher_kind.name());
    i_s.str("hmac-sha2-256");
    i_s.str("hmac-sha2-256");
    i_s.str("none");
    i_s.str("none");
    i_s.str("");
    i_s.str("");
    i_s.bool(false);
    i_s.u32(0);
    i_s.0
  }

  async fn accept_and_auth(
    stream: TcpStream,
    cipher_kind: CipherKind,
    host_key: PrivateKey,
    expect_client_pub: ssh_key::PublicKey,
  ) -> Result<(Self, OwnedReadHalf, OwnedWriteHalf), aok::Error> {
    let (mut rd, mut wr) = stream.into_split();
    let v_s = "SSH-2.0-mock_server_1.0";
    let (res, _) = wr.write_all(format!("{v_s}\r\n").into_bytes()).await;
    res?;

    let mut stash = Vec::new();
    let v_c = loop {
      if let Some(pos) = stash.iter().position(|&b| b == b'\n') {
        let line: Vec<u8> = stash.drain(..=pos).collect();
        let s = str::from_utf8(&line)?;
        break s.trim_end_matches(&['\r', '\n'][..]).to_string();
      }
      let (r, b) = rd.read(Vec::with_capacity(1024)).await;
      let n = r?;
      stash.extend_from_slice(&b[..n]);
    };

    let mut sess = Self {
      v_c,
      v_s,
      session_id: Vec::new(),
      cipher_kind,
      host_key,
      in_cipher: MockCipher::none(),
      out_cipher: MockCipher::none(),
      rx_seq: 0,
      tx_seq: 0,
      stash,
      pending: VecDeque::new(),
    };
    sess.run_kex(&mut rd, &mut wr, true, None).await?;

    // Service request -> accept.
    let sreq = sess.read_pkt(&mut rd).await;
    assert_eq!(sreq[0], 5);
    let mut acc = MockSshBuf::with_msg(6);
    acc.str("ssh-userauth");
    sess.send_pkt(&mut wr, &acc.0).await?;

    // Userauth probe (has_sig=false) -> PK_OK, then signed auth -> SUCCESS.
    let pk1 = sess.read_pkt(&mut rd).await;
    assert_eq!(pk1[0], 50);
    let mut pr1 = MockReader(&pk1[1..]);
    let _user = pr1.str();
    let _svc = pr1.str();
    let _meth = pr1.str();
    let has_sig = pr1.bool();
    let alg = pr1.str();
    let blob = pr1.bytes();
    assert!(!has_sig);
    assert_eq!(blob, expect_client_pub.to_bytes()?);

    let mut ok_pkt = MockSshBuf::with_msg(60);
    ok_pkt.str(alg);
    ok_pkt.bytes(blob);
    sess.send_pkt(&mut wr, &ok_pkt.0).await?;

    let pk2 = sess.read_pkt(&mut rd).await;
    assert_eq!(pk2[0], 50);
    sess.send_pkt(&mut wr, &[52]).await?;

    Ok((sess, rd, wr))
  }

  async fn read_pkt(&mut self, rd: &mut OwnedReadHalf) -> Vec<u8> {
    if let Some(pkt) = self.pending.pop_front() {
      return pkt;
    }
    self.read_pkt_wire(rd).await
  }

  /// Reads the next wire packet, bypassing the rekey replay queue.
  async fn read_pkt_wire(&mut self, rd: &mut OwnedReadHalf) -> Vec<u8> {
    let pkt = self
      .in_cipher
      .read_pkt(rd, &mut self.stash, self.rx_seq)
      .await;
    self.rx_seq = self.rx_seq.wrapping_add(1);
    pkt
  }

  async fn send_pkt(&mut self, wr: &mut OwnedWriteHalf, payload: &[u8]) -> Void {
    let frame = self.out_cipher.seal(self.tx_seq, payload);
    self.tx_seq = self.tx_seq.wrapping_add(1);
    let (res, _) = wr.write_all(frame).await;
    res?;
    OK
  }

  async fn run_kex(
    &mut self,
    rd: &mut OwnedReadHalf,
    wr: &mut OwnedWriteHalf,
    initial: bool,
    pre_client_kex: Option<Vec<u8>>,
  ) -> Void {
    let i_s = Self::build_kex_init(self.cipher_kind, initial);
    self.send_pkt(wr, &i_s).await?;

    let i_c = match pre_client_kex {
      Some(pkt) => pkt,
      None => loop {
        let pkt = self.read_pkt_wire(rd).await;
        if pkt[0] == 20 {
          break pkt;
        }
        // Real peers may keep sending application data until they have
        // processed our KEXINIT; replay it after the exchange instead of
        // dropping it.
        self.pending.push_back(pkt);
      },
    };
    assert_eq!(i_c[0], 20);

    let init_pkt = self.read_pkt_wire(rd).await;
    assert_eq!(init_pkt[0], 30);
    let q_c = MockReader(&init_pkt[1..]).bytes().to_vec();

    let eph_s = StaticSecret::from([if initial { 9u8 } else { 15u8 }; 32]);
    let q_s = *X25519Public::from(&eph_s).as_bytes();
    let shared = eph_s.diffie_hellman(&X25519Public::from(<[u8; 32]>::try_from(q_c.as_slice())?));
    let mut k_mp = MockSshBuf(Vec::new());
    k_mp.mpint(shared.as_bytes());

    let k_s = self.host_key.public_key().to_bytes()?;
    let mut hb = MockSshBuf(Vec::new());
    hb.str(&self.v_c);
    hb.str(self.v_s);
    hb.bytes(&i_c);
    hb.bytes(&i_s);
    hb.bytes(&k_s);
    hb.bytes(&q_c);
    hb.bytes(&q_s);
    hb.0.extend_from_slice(&k_mp.0);
    let h: [u8; 32] = Sha256::digest(&hb.0).into();
    if initial {
      self.session_id = h.to_vec();
    }
    let sig = self.host_key.try_sign(&h)?;
    let mut sig_blob = Vec::new();
    sig.encode(&mut sig_blob)?;

    let mut reply = MockSshBuf::with_msg(31);
    reply.bytes(&k_s);
    reply.bytes(&q_s);
    reply.bytes(&sig_blob);
    self.send_pkt(wr, &reply.0).await?;

    self.send_pkt(wr, &[21]).await?;
    if initial {
      self.tx_seq = 0;
    }
    self.out_cipher = MockCipher {
      kind: self.cipher_kind,
      key: derive_kex_bytes(
        &k_mp.0,
        &h,
        b'D',
        &self.session_id,
        self.cipher_kind.key_len(),
      ),
      iv: derive_kex_bytes(&k_mp.0, &h, b'B', &self.session_id, 12)
        .try_into()
        .unwrap_or([0; 12]),
    };

    let nk = self.read_pkt_wire(rd).await;
    assert_eq!(nk, [21]);
    if initial {
      self.rx_seq = 0;
    }
    self.in_cipher = MockCipher {
      kind: self.cipher_kind,
      key: derive_kex_bytes(
        &k_mp.0,
        &h,
        b'C',
        &self.session_id,
        self.cipher_kind.key_len(),
      ),
      iv: derive_kex_bytes(&k_mp.0, &h, b'A', &self.session_id, 12)
        .try_into()
        .unwrap_or([0; 12]),
    };
    OK
  }
}

#[test]
fn config_kv_and_quoted_comment_edge_cases() -> Void {
  let cfg_dir = temp_path("ssh-kv-quote");
  let sub_dir = cfg_dir.join("conf # d");
  fs::create_dir_all(&sub_dir)?;
  fs::write(
    sub_dir.join("extra.conf"),
    "Host via-inc\n  HostName=10.10.0.5\n",
  )?;

  let txt = format!(
    "\
Include \"{}/extra.conf\" # inline comment
Host kv-edge
  HostName=10.0.0.1
  Port = 2200
  IdentityFile /tmp/a=b/id_ed25519
  IdentityFile \"/tmp/dir#1/key=2\" # trailing comment
",
    sub_dir.display()
  );
  let rule_li = mpath_ssh::parse_ssh_config_in_dir(&txt, Some(&cfg_dir));
  let t = SshTarget::resolve_with_rules("kv-edge", None, None, None, None, &rule_li);
  assert_eq!(t.hostname, "10.0.0.1");
  assert_eq!(t.port, 2200);
  assert_eq!(
    t.identity_li,
    vec![
      PathBuf::from("/tmp/a=b/id_ed25519"),
      PathBuf::from("/tmp/dir#1/key=2"),
    ]
  );
  let t_inc = SshTarget::resolve_with_rules("via-inc", None, None, None, None, &rule_li);
  assert_eq!(t_inc.hostname, "10.10.0.5");

  let _ = fs::remove_dir_all(&cfg_dir);
  OK
}

#[test]
fn config_parser_table() -> Void {
  type KvCase = (
    &'static str,
    Option<&'static str>,
    Option<&'static str>,
    Option<u16>,
    &'static [&'static str],
  );
  // (line, hostname, user, port, identity files)
  let case_li: &[KvCase] = &[
    ("HostName=10.0.0.1", Some("10.0.0.1"), None, None, &[]),
    ("HostName = \"10.0.0.2\"", Some("10.0.0.2"), None, None, &[]),
    ("HostName \"a=b\"", Some("a=b"), None, None, &[]),
    (
      "HostName 10.0.0.3#frag",
      Some("10.0.0.3#frag"),
      None,
      None,
      &[],
    ),
    ("User=a=b", None, Some("a=b"), None, &[]),
    ("User \"a b\"", None, Some("a b"), None, &[]),
    ("User \"a#b\" # tail", None, Some("a#b"), None, &[]),
    ("User=a#b", None, Some("a#b"), None, &[]),
    ("User \"x\" # c", None, Some("x"), None, &[]),
    ("Port = 2200", None, None, Some(2200), &[]),
    ("Port 2222 # comment", None, None, Some(2222), &[]),
    ("IdentityFile=/tmp/a=b", None, None, None, &["/tmp/a=b"]),
    (
      "IdentityFile \"/tmp/a b#c=d\"",
      None,
      None,
      None,
      &["/tmp/a b#c=d"],
    ),
    ("IdentityFile /tmp/key#1", None, None, None, &["/tmp/key#1"]),
    (
      "IdentityFile \"/tmp/a\\\"b#c\"",
      None,
      None,
      None,
      &["/tmp/a\\\"b#c"],
    ),
  ];

  for (line, hostname, user, port, identity_li) in case_li {
    let txt = format!("Host edge\n  {line}\n");
    let rule_li = mpath_ssh::parse_ssh_config_in_dir(&txt, None);
    let rule = rule_li.first().expect("edge rule");
    assert_eq!(rule.hostname.as_deref(), *hostname, "hostname of {line}");
    assert_eq!(rule.user.as_deref(), *user, "user of {line}");
    assert_eq!(rule.port, *port, "port of {line}");
    let got_li = rule
      .identity_li
      .iter()
      .map(|p| p.to_string_lossy().into_owned())
      .collect::<Vec<_>>();
    assert_eq!(got_li, *identity_li, "identity files of {line}");
  }

  // A full-line comment never contributes a directive.
  let rule_li = mpath_ssh::parse_ssh_config_in_dir("# HostName bad\nHost ok\n  User u\n", None);
  assert_eq!(rule_li.first().and_then(|r| r.hostname.as_deref()), None);
  assert_eq!(rule_li.first().and_then(|r| r.user.as_deref()), Some("u"));
  OK
}

#[test]
fn auth_debug_redacts_secret_material() {
  let auth = SshAuthConfig {
    password: Some("pw-super-secret".into()),
    passphrase: Some("pp-super-secret".into()),
    inline_key_li: vec!["-----BEGIN OPENSSH PRIVATE KEY-----\nkey-body\n".into()],
    handshake_timeout: Some(Duration::from_secs(7)),
    rekey_byte_limit: Some(4096),
  };
  let shown = format!("{auth:?}");
  for secret in ["pw-super-secret", "pp-super-secret", "key-body"] {
    assert!(!shown.contains(secret), "leaked {secret} in {shown}");
  }
  assert!(shown.contains("SshAuthConfig"));
  assert!(shown.contains("<redacted>"));
  assert!(shown.contains("Some(4096)"));
}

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
    let jump_host_key = PrivateKey::from(Ed25519Keypair::from_seed(&[51u8; 32]));
    let target_host_key = PrivateKey::from(Ed25519Keypair::from_seed(&[52u8; 32]));
    let client_key = PrivateKey::from(Ed25519Keypair::from_seed(&[53u8; 32]));
    let client_pem = client_key.to_openssh(LineEnding::LF)?.to_string();
    let core = current_net_core();

    let target_listener = TcpListener::bind(core.clone(), SocketAddr::from(([127, 0, 0, 1], 0)))?;
    let target_addr = target_listener.local_addr()?;
    let thk = target_host_key.clone();
    let tcp_pub = client_key.public_key().clone();
    let target_task = rt.spawn(async move {
      let (stream, _) = target_listener.accept().await.expect("accept target");
      let _ = run_mock_ssh_server(stream, CipherKind::ChaCha20Poly1305, thk, tcp_pub, false).await;
    });

    let jump_listener = TcpListener::bind(core.clone(), SocketAddr::from(([127, 0, 0, 1], 0)))?;
    let jump_addr = jump_listener.local_addr()?;
    let jhk = jump_host_key.clone();
    let jcp = client_key.public_key().clone();
    let jump_core = core.clone();
    let jump_task = rt.spawn(async move {
      let (stream, _) = jump_listener.accept().await.expect("accept jump");
      let (mut sess, mut ssh_rd, mut ssh_wr) =
        MockSrvSession::accept_and_auth(stream, CipherKind::ChaCha20Poly1305, jhk, jcp)
          .await
          .expect("jump auth");

      let open = sess.read_pkt(&mut ssh_rd).await;
      assert_eq!(open[0], 90);
      let mut or = MockReader(&open[1..]);
      assert_eq!(or.str(), "direct-tcpip");
      let cli_chan = or.u32();
      let _init_win = or.u32();
      let _max_pkt = or.u32();
      let dst_host = or.str();
      let dst_port = or.u32();
      assert_eq!(dst_host, "127.0.0.1");
      assert_eq!(dst_port, u32::from(target_addr.port()));

      let fwd_stream = TcpStream::connect(jump_core, target_addr)
        .await
        .expect("jump tcp connect");
      let (mut fwd_rd, mut fwd_wr) = fwd_stream.into_split();

      let mut conf = MockSshBuf::with_msg(91);
      conf.u32(cli_chan);
      conf.u32(88);
      conf.u32(256 * 1024);
      conf.u32(32 * 1024);
      sess.send_pkt(&mut ssh_wr, &conf.0).await.expect("conf");

      let wr_shared = Rc::new(Mutex::new((sess.out_cipher, sess.tx_seq, ssh_wr)));
      let mut in_cipher = sess.in_cipher;
      let mut rx_seq = sess.rx_seq;
      let mut stash = sess.stash;

      let up_wr = Rc::clone(&wr_shared);
      let down_task = spawn_local(async move {
        let mut buf = vec![0u8; 16 * 1024];
        loop {
          let (res, b) = fwd_rd.read(buf).await;
          buf = b;
          let Ok(n) = res else {
            break;
          };
          if n == 0 {
            break;
          }
          let mut data = MockSshBuf::with_msg(94);
          data.u32(cli_chan);
          data.bytes(&buf[..n]);
          let mut g = up_wr.lock().await;
          let (ref mut oc, ref mut seq, ref mut swr) = *g;
          let frame = oc.seal(*seq, &data.0);
          *seq = seq.wrapping_add(1);
          let (wres, _) = swr.write_all(frame).await;
          if wres.is_err() {
            break;
          }
        }
        let mut eof = MockSshBuf::with_msg(96);
        eof.u32(cli_chan);
        let mut g = up_wr.lock().await;
        let (ref mut oc, ref mut seq, ref mut swr) = *g;
        let frame = oc.seal(*seq, &eof.0);
        *seq = seq.wrapping_add(1);
        let _ = swr.write_all(frame).await;
      });

      loop {
        if stash.is_empty() {
          let (res, b) = ssh_rd.read(Vec::with_capacity(4096)).await;
          match res {
            Ok(0) | Err(_) => break,
            Ok(n) => stash.extend_from_slice(&b[..n]),
          }
        }
        while stash.len() >= 4 {
          let pkt = in_cipher.read_pkt(&mut ssh_rd, &mut stash, rx_seq).await;
          rx_seq = rx_seq.wrapping_add(1);
          match pkt[0] {
            94 => {
              let mut dr = MockReader(&pkt[1..]);
              let _ch = dr.u32();
              let payload = dr.bytes().to_vec();
              let (wres, _) = fwd_wr.write_all(payload).await;
              if wres.is_err() {
                break;
              }
            }
            96 | 97 => break,
            _ => {}
          }
          if stash.is_empty() {
            break;
          }
        }
      }
      down_task.abort();
    });

    let target = SshTarget {
      host: "127.0.0.1".into(),
      hostname: "127.0.0.1".into(),
      port: target_addr.port(),
      user: "tester".into(),
      identity_li: Vec::new(),
      host_key_policy: HostKeyPolicy::Insecure,
      known_hosts_path: None,
      proxy_jump_li: vec![format!("127.0.0.1:{}", jump_addr.port())],
      request_tty: RequestTty::Auto,
    };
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

async fn run_mock_ssh_rekey_server(
  stream: TcpStream,
  cipher_kind: CipherKind,
  host_key: PrivateKey,
  expect_client_pub: ssh_key::PublicKey,
  server_initiated: bool,
) -> Void {
  let (mut sess, mut rd, mut wr) =
    MockSrvSession::accept_and_auth(stream, cipher_kind, host_key, expect_client_pub).await?;

  let open = sess.read_pkt(&mut rd).await;
  assert_eq!(open[0], 90);
  let mut or = MockReader(&open[1..]);
  let _ctype = or.str();
  let cli_chan = or.u32();
  let mut conf = MockSshBuf::with_msg(91);
  conf.u32(cli_chan);
  conf.u32(77);
  conf.u32(256 * 1024);
  conf.u32(32 * 1024);
  sess.send_pkt(&mut wr, &conf.0).await?;

  let exec = sess.read_pkt(&mut rd).await;
  assert_eq!(exec[0], 98);
  let mut succ = MockSshBuf::with_msg(99);
  succ.u32(cli_chan);
  sess.send_pkt(&mut wr, &succ.0).await?;

  let mut pre = MockSshBuf::with_msg(94);
  pre.u32(cli_chan);
  pre.bytes(mpath_ssh::CTL_PRELUDE);
  sess.send_pkt(&mut wr, &pre.0).await?;

  if server_initiated {
    // Queue one in-flight application message right before initiating SSH_MSG_KEXINIT so
    // the client must preserve it across rekey instead of losing or misparsing it.
    let inflight = ControlMsg::new(0x0106, 1, b"inflight-before-rekey".to_vec());
    let framed = encode_ctl_msg_frame(&inflight)?;
    let mut data_pkt = MockSshBuf::with_msg(94);
    data_pkt.u32(cli_chan);
    data_pkt.bytes(&framed);
    sess.send_pkt(&mut wr, &data_pkt.0).await?;

    sess.run_kex(&mut rd, &mut wr, false, None).await?;
  }

  let mut ctl_buf = Vec::new();
  loop {
    if sess.stash.is_empty() && sess.pending.is_empty() {
      let (res, b) = rd.read(Vec::with_capacity(4096)).await;
      match res {
        Ok(0) | Err(_) => break,
        Ok(n) => sess.stash.extend_from_slice(&b[..n]),
      }
    }
    let pkt = sess.read_pkt(&mut rd).await;
    match pkt[0] {
      20 => {
        sess.run_kex(&mut rd, &mut wr, false, Some(pkt)).await?;
      }
      94 => {
        let mut dr = MockReader(&pkt[1..]);
        let _ch = dr.u32();
        ctl_buf.extend_from_slice(dr.bytes());
        while ctl_buf.len() >= 4 {
          let mlen = u32::from_be_bytes(ctl_buf[..4].try_into()?) as usize;
          if ctl_buf.len() < 4 + mlen {
            break;
          }
          let mut r = Reader::new(&ctl_buf[4..4 + mlen]);
          let msg: ControlMsg = Decode::decode(&mut r)?;
          ctl_buf.drain(..4 + mlen);
          let reply = ControlMsg::new(0x0106, msg.req_id, msg.payload);
          let framed = encode_ctl_msg_frame(&reply)?;
          let mut srv_data = MockSshBuf::with_msg(94);
          srv_data.u32(cli_chan);
          srv_data.bytes(&framed);
          sess.send_pkt(&mut wr, &srv_data.0).await?;
        }
      }
      96 | 97 => break,
      _ => {}
    }
  }
  OK
}

#[test]
fn ssh_rekey_server_initiated_and_client_byte_threshold() -> Void {
  let rt = Runtime::new()?;
  rt.block_on(async {
    let host_key = PrivateKey::from(Ed25519Keypair::from_seed(&[61u8; 32]));
    let client_key = PrivateKey::from(Ed25519Keypair::from_seed(&[62u8; 32]));
    let client_pem = client_key.to_openssh(LineEnding::LF)?.to_string();
    let core = current_net_core();

    // 1. Server-initiated rekey with in-flight ControlMsg queued just before SSH_MSG_KEXINIT.
    {
      let listener = TcpListener::bind(core.clone(), SocketAddr::from(([127, 0, 0, 1], 0)))?;
      let addr = listener.local_addr()?;
      let hk = host_key.clone();
      let cp = client_key.public_key().clone();
      let srv_task = rt.spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept");
        let r = run_mock_ssh_rekey_server(stream, CipherKind::ChaCha20Poly1305, hk, cp, true).await;
        let _ = r;
      });
      let target = SshTarget {
        host: "127.0.0.1".into(),
        hostname: "127.0.0.1".into(),
        port: addr.port(),
        user: "tester".into(),
        identity_li: Vec::new(),
        host_key_policy: HostKeyPolicy::Insecure,
        known_hosts_path: None,
        proxy_jump_li: Vec::new(),
        request_tty: RequestTty::Auto,
      };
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

    // 2. Client-initiated rekey triggered by byte threshold across both AEAD ciphers.
    for cipher_kind in [CipherKind::ChaCha20Poly1305, CipherKind::Aes256Gcm] {
      let listener = TcpListener::bind(core.clone(), SocketAddr::from(([127, 0, 0, 1], 0)))?;
      let addr = listener.local_addr()?;
      let hk = host_key.clone();
      let cp = client_key.public_key().clone();
      let srv_task = rt.spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept");
        let _ = run_mock_ssh_rekey_server(stream, cipher_kind, hk, cp, false).await;
      });
      let target = SshTarget {
        host: "127.0.0.1".into(),
        hostname: "127.0.0.1".into(),
        port: addr.port(),
        user: "tester".into(),
        identity_li: Vec::new(),
        host_key_policy: HostKeyPolicy::Insecure,
        known_hosts_path: None,
        proxy_jump_li: Vec::new(),
        request_tty: RequestTty::Auto,
      };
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
    OK
  })
}

#[test]
fn handshake_timeout_returns_timeout_error() -> Void {
  let rt = Runtime::new()?;
  rt.block_on(async {
    let core = current_net_core();
    let listener = TcpListener::bind(core, SocketAddr::from(([127, 0, 0, 1], 0)))?;
    let addr = listener.local_addr()?;
    let srv_task = rt.spawn(async move {
      let (_stream, _) = listener.accept().await.expect("accept");
      sleep(Duration::from_millis(600)).await;
    });
    let target = SshTarget {
      host: "127.0.0.1".into(),
      hostname: "127.0.0.1".into(),
      port: addr.port(),
      user: "tester".into(),
      identity_li: Vec::new(),
      host_key_policy: HostKeyPolicy::Insecure,
      known_hosts_path: None,
      proxy_jump_li: Vec::new(),
      request_tty: RequestTty::Auto,
    };
    let mut auth = SshAuthConfig::default();
    auth.handshake_timeout = Some(Duration::from_millis(120));
    let started = Instant::now();
    let err = match SshClient::connect(&target, &auth).await {
      Ok(_) => panic!("stalled handshake must time out"),
      Err(e) => e,
    };
    assert!(
      matches!(err, Error::Timeout),
      "expected Timeout, got {err:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(1));
    let _ = srv_task.await;
    OK
  })
}

/// Bounded writer that parks inside its first `write` until released, and flips
/// `closed` when the writer thread drops it.
struct GateWriter {
  seen_prelude: bool,
  gate_open: bool,
  entered_tx: Sender<()>,
  gate_rx: Receiver<()>,
  closed_tx: Sender<()>,
}

impl Write for GateWriter {
  fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
    // Write 0 is the `MPCTL1\n` prelude emitted by the constructor; frame
    // writes start at 1 and park here until the test releases the gate.
    if self.seen_prelude {
      if !self.gate_open {
        let _ = self.entered_tx.send(());
        // A closed gate channel also opens the gate so a panicking test
        // cannot wedge this thread forever.
        self.gate_open = true;
        let _ = self.gate_rx.recv();
      }
    } else {
      self.seen_prelude = true;
    }
    Ok(buf.len())
  }

  fn flush(&mut self) -> io::Result<()> {
    Ok(())
  }
}

impl Drop for GateWriter {
  fn drop(&mut self) {
    let _ = self.closed_tx.send(());
  }
}

/// `drop` must never join the writer thread: with a full queue and a writer
/// parked inside `write_all`, the old `try_send(None)` + `join` path hung.
#[test]
fn stdio_pipe_drop_cancels_stuck_writer() -> Void {
  let rt = Runtime::new()?;
  rt.block_on(async {
    let (entered_tx, entered_rx) = mpsc::channel();
    let (gate_tx, gate_rx) = mpsc::channel();
    let (closed_tx, closed_rx) = mpsc::channel();
    let writer = GateWriter {
      seen_prelude: false,
      gate_open: false,
      entered_tx,
      gate_rx,
      closed_tx,
    };
    let ctl = StdioControlChannel::from_pipes(PeerEndpoint::ssh(b"drop"), io::empty(), writer)?;

    // Fill the bounded queue; the writer thread pulls the first frame and parks.
    for req_id in 0..64u32 {
      ctl
        .send(&ControlMsg::new(0x0101, req_id, b"payload".to_vec()))
        .await?;
    }
    entered_rx
      .recv_timeout(Duration::from_secs(2))
      .expect("writer never entered write_all");

    // Watchdog: if `drop` regresses to joining the parked writer, release the
    // gate on timeout so `drop` returns and the assertion below fails instead
    // of hanging the test process.
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let gate_tx_watchdog = gate_tx.clone();
    let watchdog = thread::spawn(move || {
      if done_rx.recv_timeout(Duration::from_secs(2)).is_err() {
        let _ = gate_tx_watchdog.send(());
      }
    });
    let started = Instant::now();
    drop(ctl);
    let elapsed = started.elapsed();
    let _ = done_tx.send(());
    let _ = gate_tx.send(());
    watchdog.join().unwrap();
    assert!(
      elapsed < Duration::from_millis(500),
      "drop must not join a writer stuck in write_all (took {elapsed:?})"
    );
    closed_rx
      .recv_timeout(Duration::from_secs(2))
      .expect("writer thread must exit after the blocked write returns");
    OK
  })
}
