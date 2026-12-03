use std::{collections::VecDeque, str};

use hio::{
  buf::{AsyncReadRent, WriteRentExt},
  tcp::{OwnedReadHalf, OwnedWriteHalf, TcpStream},
};
use sha2::{Digest, Sha256};
use signature::Signer;
use ssh_encoding::Encode as _;
use ssh_key::{PrivateKey, PublicKey};
use x25519_dalek::{PublicKey as X25519Public, StaticSecret};

use super::{MockCipher, MockSshBuf, MockSshReader, derive_kex_bytes};
use crate::{CipherKind, Error, Result};

mod ctl;
mod forward;

pub use ctl::{ChannelOpen, CtlEchoCfg, MockControlChannel};

const SSH_MSG_KEXINIT: u8 = 20;
const SSH_MSG_NEWKEYS: u8 = 21;
const SSH_MSG_KEX_ECDH_INIT: u8 = 30;
const SSH_MSG_KEX_ECDH_REPLY: u8 = 31;
const SSH_MSG_SERVICE_REQUEST: u8 = 5;
const SSH_MSG_SERVICE_ACCEPT: u8 = 6;
const SSH_MSG_USERAUTH_REQUEST: u8 = 50;
const SSH_MSG_USERAUTH_FAILURE: u8 = 51;
const SSH_MSG_USERAUTH_SUCCESS: u8 = 52;
const SSH_MSG_USERAUTH_PK_OK: u8 = 60;

/// Configuration for [`MockSshServer`].
#[derive(Clone)]
pub struct MockSshServer {
  host_key: PrivateKey,
  client_pub: Option<PublicKey>,
  cipher: CipherKind,
  strict: bool,
  banner: &'static str,
}

impl MockSshServer {
  #[must_use]
  pub fn new(host_key: PrivateKey) -> Self {
    Self {
      host_key,
      client_pub: None,
      cipher: CipherKind::ChaCha20Poly1305,
      strict: true,
      banner: "SSH-2.0-mock_server_1.0",
    }
  }

  /// Asserts the client's public-key probe matches `client_pub`.
  #[must_use]
  pub fn client_key(mut self, client_pub: PublicKey) -> Self {
    self.client_pub = Some(client_pub);
    self
  }

  #[must_use]
  pub const fn cipher(mut self, cipher: CipherKind) -> Self {
    self.cipher = cipher;
    self
  }

  #[must_use]
  pub const fn strict_kex(mut self, strict: bool) -> Self {
    self.strict = strict;
    self
  }

  #[must_use]
  pub const fn banner(mut self, banner: &'static str) -> Self {
    self.banner = banner;
    self
  }

  /// Accepts one TCP connection, runs KEX and public-key userauth, and returns the session.
  pub async fn accept(self, stream: TcpStream) -> Result<MockSshSession> {
    let (mut rd, mut wr) = stream.into_split();
    wr.write_all(format!("{}\r\n", self.banner).into_bytes())
      .await
      .0?;

    let mut stash = Vec::new();
    let v_c = read_line(&mut rd, &mut stash).await?;
    let mut sess = MockSshSession {
      v_c,
      v_s: self.banner,
      session_id: Vec::new(),
      cipher_kind: self.cipher,
      host_key: self.host_key,
      client_pub: self.client_pub,
      strict: self.strict,
      in_cipher: MockCipher::none(),
      out_cipher: MockCipher::none(),
      rx_seq: 0,
      tx_seq: 0,
      stash,
      pending: VecDeque::new(),
      rd,
      wr,
    };
    sess.run_kex(true, None).await?;
    sess.accept_auth().await?;
    Ok(sess)
  }
}

pub(super) struct MockRxState {
  pub(super) rd: OwnedReadHalf,
  pub(super) in_cipher: MockCipher,
  pub(super) rx_seq: u32,
  pub(super) stash: Vec<u8>,
  pub(super) pending: VecDeque<Vec<u8>>,
}

pub(super) struct MockTxState {
  pub(super) wr: OwnedWriteHalf,
  pub(super) out_cipher: MockCipher,
  pub(super) tx_seq: u32,
}

pub(super) struct MockRx<'a> {
  rd: &'a mut OwnedReadHalf,
  in_cipher: &'a mut MockCipher,
  rx_seq: &'a mut u32,
  stash: &'a mut Vec<u8>,
  pending: &'a mut VecDeque<Vec<u8>>,
}

pub(super) struct MockTx<'a> {
  wr: &'a mut OwnedWriteHalf,
  out_cipher: &'a mut MockCipher,
  tx_seq: &'a mut u32,
}

#[derive(Clone)]
pub(super) struct MockKexMeta {
  pub(super) v_c: String,
  pub(super) v_s: &'static str,
  pub(super) session_id: Vec<u8>,
  pub(super) cipher_kind: CipherKind,
  pub(super) host_key: PrivateKey,
  pub(super) strict: bool,
}

impl MockRxState {
  pub(super) async fn read_wire(&mut self) -> Result<Vec<u8>> {
    self.as_mut().read_wire().await
  }

  pub(super) fn as_mut(&mut self) -> MockRx<'_> {
    MockRx {
      rd: &mut self.rd,
      in_cipher: &mut self.in_cipher,
      rx_seq: &mut self.rx_seq,
      stash: &mut self.stash,
      pending: &mut self.pending,
    }
  }
}

impl MockTxState {
  pub(super) async fn write_pkt(&mut self, payload: &[u8]) -> Result<()> {
    self.as_mut().write_pkt(payload).await
  }

  pub(super) fn as_mut(&mut self) -> MockTx<'_> {
    MockTx {
      wr: &mut self.wr,
      out_cipher: &mut self.out_cipher,
      tx_seq: &mut self.tx_seq,
    }
  }
}

impl MockRx<'_> {
  async fn read_wire(&mut self) -> Result<Vec<u8>> {
    let pkt = self
      .in_cipher
      .read_pkt(self.rd, self.stash, *self.rx_seq)
      .await
      .ok_or(Error::Closed)?;
    *self.rx_seq = self.rx_seq.wrapping_add(1);
    Ok(pkt)
  }
}

impl MockTx<'_> {
  async fn write_pkt(&mut self, payload: &[u8]) -> Result<()> {
    let frame = self.out_cipher.seal(*self.tx_seq, payload);
    *self.tx_seq = self.tx_seq.wrapping_add(1);
    self.wr.write_all(frame).await.0?;
    Ok(())
  }
}

pub(super) async fn run_kex_halves(
  meta: &mut MockKexMeta,
  rx: &mut MockRx<'_>,
  tx: &mut MockTx<'_>,
  initial: bool,
  pre_client_kex: Option<Vec<u8>>,
) -> Result<()> {
  let i_s = build_kex_init(meta.cipher_kind, meta.strict);
  tx.write_pkt(&i_s).await?;

  let i_c = match pre_client_kex {
    Some(pkt) => pkt,
    None => loop {
      let pkt = rx.read_wire().await?;
      if pkt.first().copied() == Some(SSH_MSG_KEXINIT) {
        break pkt;
      }
      // Peers may keep sending application data until they process our
      // KEXINIT; replay it after the exchange instead of dropping it.
      rx.pending.push_back(pkt);
    },
  };
  if i_c.first().copied() != Some(SSH_MSG_KEXINIT) {
    return Err(Error::Protocol("mock expected client KEXINIT".into()));
  }

  let init_pkt = rx.read_wire().await?;
  if init_pkt.first().copied() != Some(SSH_MSG_KEX_ECDH_INIT) {
    return Err(Error::Protocol("mock expected KEX_ECDH_INIT".into()));
  }
  let q_c = MockSshReader::new(&init_pkt[1..]).bytes()?.to_vec();

  let eph_s = StaticSecret::from([if initial { 9u8 } else { 15u8 }; 32]);
  let q_s = *X25519Public::from(&eph_s).as_bytes();
  let q_c_arr: [u8; 32] = q_c
    .as_slice()
    .try_into()
    .map_err(|_| Error::Protocol("mock invalid client curve25519 key".into()))?;
  let shared = eph_s.diffie_hellman(&X25519Public::from(q_c_arr));
  let mut k_mp = MockSshBuf::new();
  k_mp.mpint(shared.as_bytes());

  let k_s = meta.host_key.public_key().to_bytes()?;
  let mut hb = MockSshBuf::new();
  hb.str(&meta.v_c);
  hb.str(meta.v_s);
  hb.bytes(&i_c);
  hb.bytes(&i_s);
  hb.bytes(&k_s);
  hb.bytes(&q_c);
  hb.bytes(&q_s);
  hb.raw(k_mp.as_slice());
  let h: [u8; 32] = Sha256::digest(hb.as_slice()).into();
  if initial {
    meta.session_id = h.to_vec();
  }
  let sig = meta
    .host_key
    .try_sign(&h)
    .map_err(|_| Error::Crypto("mock host key signing failed"))?;
  let mut sig_blob = Vec::new();
  sig.encode(&mut sig_blob)?;

  let mut reply = MockSshBuf::with_msg(SSH_MSG_KEX_ECDH_REPLY);
  reply.bytes(&k_s);
  reply.bytes(&q_s);
  reply.bytes(&sig_blob);
  tx.write_pkt(reply.as_slice()).await?;
  tx.write_pkt(&[SSH_MSG_NEWKEYS]).await?;
  if meta.strict {
    *tx.tx_seq = 0;
  }
  *tx.out_cipher = MockCipher::from_kex(
    meta.cipher_kind,
    derive_kex_bytes(
      k_mp.as_slice(),
      &h,
      b'D',
      &meta.session_id,
      meta.cipher_kind.key_len(),
    ),
    derive_kex_bytes(k_mp.as_slice(), &h, b'B', &meta.session_id, 12)
      .try_into()
      .unwrap_or([0; 12]),
  );

  let nk = rx.read_wire().await?;
  if nk.as_slice() != [SSH_MSG_NEWKEYS] {
    return Err(Error::Protocol("mock expected SSH_MSG_NEWKEYS".into()));
  }
  if meta.strict {
    *rx.rx_seq = 0;
  }
  *rx.in_cipher = MockCipher::from_kex(
    meta.cipher_kind,
    derive_kex_bytes(
      k_mp.as_slice(),
      &h,
      b'C',
      &meta.session_id,
      meta.cipher_kind.key_len(),
    ),
    derive_kex_bytes(k_mp.as_slice(), &h, b'A', &meta.session_id, 12)
      .try_into()
      .unwrap_or([0; 12]),
  );
  Ok(())
}

fn build_kex_init(cipher_kind: CipherKind, strict: bool) -> Vec<u8> {
  let mut i_s = MockSshBuf::with_msg(SSH_MSG_KEXINIT);
  i_s.raw(&[7u8; 16]);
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
  i_s.into_vec()
}

/// State of one mock SSH server connection after KEX and userauth.
pub struct MockSshSession {
  pub v_c: String,
  pub v_s: &'static str,
  pub session_id: Vec<u8>,
  pub cipher_kind: CipherKind,
  pub host_key: PrivateKey,
  client_pub: Option<PublicKey>,
  strict: bool,
  pub in_cipher: MockCipher,
  pub out_cipher: MockCipher,
  pub rx_seq: u32,
  pub tx_seq: u32,
  pub stash: Vec<u8>,
  /// Packets that arrived while a key exchange was running; replayed first.
  pub pending: VecDeque<Vec<u8>>,
  pub(super) rd: OwnedReadHalf,
  pub(super) wr: OwnedWriteHalf,
}

impl MockSshSession {
  async fn accept_auth(&mut self) -> Result<()> {
    let sreq = self.read_packet().await?;
    if sreq.first().copied() != Some(SSH_MSG_SERVICE_REQUEST) {
      return Err(Error::Protocol(
        "mock expected SSH_MSG_SERVICE_REQUEST".into(),
      ));
    }
    let mut acc = MockSshBuf::with_msg(SSH_MSG_SERVICE_ACCEPT);
    acc.str("ssh-userauth");
    self.write_packet(acc.as_slice()).await?;

    let expected_blob = match &self.client_pub {
      Some(expected) => Some(expected.to_bytes()?),
      None => None,
    };

    loop {
      let req = self.read_packet().await?;
      if req.first().copied() != Some(SSH_MSG_USERAUTH_REQUEST) {
        return Err(Error::Protocol("mock expected userauth request".into()));
      }
      let mut pr = MockSshReader::new(&req[1..]);
      let _user = pr.str()?;
      let _svc = pr.str()?;
      let method = pr.str()?;
      if method != "publickey" {
        let mut fail = MockSshBuf::with_msg(SSH_MSG_USERAUTH_FAILURE);
        fail.str("publickey");
        fail.bool(false);
        self.write_packet(fail.as_slice()).await?;
        continue;
      }
      let has_sig = pr.bool()?;
      let alg = pr.str()?.to_string();
      let blob = pr.bytes()?;
      if expected_blob.as_deref().is_some_and(|exp| blob != exp) {
        let mut fail = MockSshBuf::with_msg(SSH_MSG_USERAUTH_FAILURE);
        fail.str("publickey");
        fail.bool(false);
        self.write_packet(fail.as_slice()).await?;
        continue;
      }
      if has_sig {
        self.write_packet(&[SSH_MSG_USERAUTH_SUCCESS]).await?;
        return Ok(());
      }
      let mut ok = MockSshBuf::with_msg(SSH_MSG_USERAUTH_PK_OK);
      ok.str(&alg);
      ok.bytes(blob);
      self.write_packet(ok.as_slice()).await?;
    }
  }

  /// Reads the next packet, replaying any packet deferred across a rekey first.
  pub async fn read_packet(&mut self) -> Result<Vec<u8>> {
    if let Some(pkt) = self.pending.pop_front() {
      return Ok(pkt);
    }
    self.read_wire_packet().await
  }

  /// Reads and decrypts the next wire packet, bypassing the rekey replay queue.
  pub async fn read_wire_packet(&mut self) -> Result<Vec<u8>> {
    let pkt = self
      .in_cipher
      .read_pkt(&mut self.rd, &mut self.stash, self.rx_seq)
      .await
      .ok_or(Error::Closed)?;
    self.rx_seq = self.rx_seq.wrapping_add(1);
    Ok(pkt)
  }

  /// Encrypts and writes one SSH payload.
  pub async fn write_packet(&mut self, payload: &[u8]) -> Result<()> {
    let frame = self.out_cipher.seal(self.tx_seq, payload);
    self.tx_seq = self.tx_seq.wrapping_add(1);
    self.wr.write_all(frame).await.0?;
    Ok(())
  }

  /// Runs one full RFC 4253 key exchange (initial or mid-session re-exchange).
  pub async fn run_kex(&mut self, initial: bool, pre_client_kex: Option<Vec<u8>>) -> Result<()> {
    let mut meta = MockKexMeta {
      v_c: self.v_c.clone(),
      v_s: self.v_s,
      session_id: self.session_id.clone(),
      cipher_kind: self.cipher_kind,
      host_key: self.host_key.clone(),
      strict: self.strict,
    };
    let mut rx = MockRx {
      rd: &mut self.rd,
      in_cipher: &mut self.in_cipher,
      rx_seq: &mut self.rx_seq,
      stash: &mut self.stash,
      pending: &mut self.pending,
    };
    let mut tx = MockTx {
      wr: &mut self.wr,
      out_cipher: &mut self.out_cipher,
      tx_seq: &mut self.tx_seq,
    };
    let res = run_kex_halves(&mut meta, &mut rx, &mut tx, initial, pre_client_kex).await;
    self.session_id = meta.session_id;
    res
  }
}

async fn read_line(rd: &mut OwnedReadHalf, stash: &mut Vec<u8>) -> Result<String> {
  loop {
    if let Some(pos) = stash.iter().position(|&b| b == b'\n') {
      let line: Vec<u8> = stash.drain(..=pos).collect();
      let text =
        str::from_utf8(&line).map_err(|_| Error::Protocol("mock invalid client banner".into()))?;
      return Ok(text.trim_end_matches(['\r', '\n']).to_string());
    }
    let (res, buf) = rd.read(Vec::with_capacity(1024)).await;
    let n = res?;
    if n == 0 {
      return Err(Error::Closed);
    }
    stash.extend_from_slice(&buf[..n]);
  }
}
