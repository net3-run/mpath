use std::rc::Rc;

use hio::time::timeout;
use sha2::{Digest, Sha256};
use signature::Verifier;
use ssh_key::{PublicKey, Signature};
use subtle::ConstantTimeEq;
use x25519_dalek::{PublicKey as X25519Public, StaticSecret};
use zeroize::Zeroizing;

use crate::{
  Error, Result,
  cipher::{CipherKind, CipherState},
  config::SshTarget,
  known_host::{KnownHostCheck, verify_known_host_pair_async},
  transport::{CLIENT_VERSION, RekeyFailGuard, SshRx, SshTransport, SshTx, recv_kex_phase_packet},
  wire::{SshBuf, SshReader},
};

pub(crate) const SSH_MSG_KEXINIT: u8 = 20;
const SSH_MSG_NEWKEYS: u8 = 21;
const SSH_MSG_KEX_ECDH_INIT: u8 = 30;
const SSH_MSG_KEX_ECDH_REPLY: u8 = 31;
const SSH_MSG_DISCONNECT: u8 = 1;
const SSH_MSG_IGNORE: u8 = 2;
const SSH_MSG_DEBUG: u8 = 4;
const SSH_MSG_EXT_INFO: u8 = 7;

const CLIENT_KEX_ALG_LI: &[&str] = &[
  "curve25519-sha256",
  "curve25519-sha256@libssh.org",
  "ext-info-c",
  "kex-strict-c-v00@openssh.com",
];
const CLIENT_HOST_ALG_LI: &[&str] = &[
  "ssh-ed25519",
  "rsa-sha2-512",
  "rsa-sha2-256",
  "ecdsa-sha2-nistp256",
];
const CLIENT_CIPHER_ALG_LI: &[&str] = &[
  "chacha20-poly1305@openssh.com",
  "aes256-gcm@openssh.com",
  "aes128-gcm@openssh.com",
];
const CLIENT_MAC_ALG_LI: &[&str] = &["hmac-sha2-256-etm@openssh.com", "hmac-sha2-256"];
const CLIENT_COMP_ALG_LI: &[&str] = &["none"];

enum HostKeyCheckMode<'a> {
  Initial(&'a SshTarget),
  Rekey(Option<PublicKey>),
}

/// Negotiates banner, Curve25519 KEX, host-key verification, and AEAD cipher activation.
pub(crate) async fn perform_kex(transport: &mut SshTransport, target: &SshTarget) -> Result<()> {
  let banner_line = format!("{CLIENT_VERSION}\r\n");
  transport.tx.write_raw(banner_line.as_bytes()).await?;
  let server_banner = transport.rx.read_banner().await?;

  let client_kex = build_kex_init()?;
  transport.send_packet(&client_kex).await?;

  let server_kex = transport.recv_kex_packet().await?;
  if server_kex.first().copied() != Some(SSH_MSG_KEXINIT) {
    return Err(Error::Protocol(format!(
      "expected SSH_MSG_KEXINIT, got {}",
      server_kex.first().copied().unwrap_or(0)
    )));
  }

  let neg = parse_and_negotiate(&server_kex)?;
  if neg.strict_kex && transport.rx.seq != 1 {
    return Err(Error::Protocol(
      "strict kex requires KEXINIT as the first packet".into(),
    ));
  }
  if neg.skip_guessed_pkt {
    let _ = transport.recv_kex_packet().await?;
  }

  let exchange_hash = run_ecdh_and_newkeys(
    &mut transport.rx,
    &mut transport.tx,
    &KexExchangeCfg {
      server_banner: &server_banner,
      client_kex: &client_kex,
      server_kex: &server_kex,
      neg: &neg,
      session_id: None,
      strict_kex: neg.strict_kex,
    },
    HostKeyCheckMode::Initial(target),
  )
  .await?;

  transport.session_id = exchange_hash.to_vec();
  let mut st = transport.rx.rekey.borrow_mut();
  st.server_banner = server_banner;
  st.session_id.clone_from(&transport.session_id);
  st.strict_kex = neg.strict_kex;
  st.reset_traffic_cnt();
  Ok(())
}

/// Runs mid-session RFC 4253 key re-exchange, preserving original `session_id` and sequence counters.
pub(crate) async fn perform_rekey(
  rx: &mut SshRx,
  tx: &mut SshTx,
  server_kex_opt: Option<Vec<u8>>,
) -> Result<()> {
  let rekey_ref = Rc::clone(&rx.rekey);
  let (io_timeout, server_banner, session_id, expected_host_key, strict_kex, existing_client_kex) = {
    let mut st = rekey_ref.borrow_mut();
    if st.failed {
      return Err(Error::Closed);
    }
    st.in_progress = true;
    (
      st.io_timeout,
      st.server_banner.clone(),
      st.session_id.clone(),
      st.host_key.clone(),
      st.strict_kex,
      st.pending_client_kex.take(),
    )
  };
  let mut guard = RekeyFailGuard::new(Rc::clone(&rekey_ref));

  timeout(io_timeout, async {
    let client_kex = match existing_client_kex {
      Some(pkt) => pkt,
      None => {
        let pkt = build_kex_init()?;
        tx.send_packet(&pkt).await?;
        pkt
      }
    };

    let server_kex = match server_kex_opt {
      Some(pkt) => pkt,
      None => recv_peer_kex_init(rx).await?,
    };

    let neg = parse_and_negotiate(&server_kex)?;
    if neg.skip_guessed_pkt {
      let _ = recv_kex_phase_packet(rx, false).await?;
    }

    let _ = run_ecdh_and_newkeys(
      rx,
      tx,
      &KexExchangeCfg {
        server_banner: &server_banner,
        client_kex: &client_kex,
        server_kex: &server_kex,
        neg: &neg,
        session_id: Some(&session_id),
        strict_kex,
      },
      HostKeyCheckMode::Rekey(expected_host_key),
    )
    .await?;
    Ok::<_, Error>(())
  })
  .await
  .map_err(|_| Error::Timeout)??;

  guard.disarm();
  rekey_ref.borrow_mut().finish_rekey();
  Ok(())
}

async fn recv_peer_kex_init(rx: &mut SshRx) -> Result<Vec<u8>> {
  loop {
    let pkt = rx.recv_packet_raw().await?;
    match pkt.first().copied() {
      Some(SSH_MSG_KEXINIT) => return Ok(pkt),
      Some(SSH_MSG_DISCONNECT) => return Err(Error::Closed),
      Some(SSH_MSG_IGNORE | SSH_MSG_DEBUG | SSH_MSG_EXT_INFO) => continue,
      Some(_) => rx.push_pending_rx(pkt)?,
      None => return Err(Error::Protocol("empty ssh payload".into())),
    }
  }
}

struct KexExchangeCfg<'a> {
  server_banner: &'a str,
  client_kex: &'a [u8],
  server_kex: &'a [u8],
  neg: &'a Negotiated,
  session_id: Option<&'a [u8]>,
  strict_kex: bool,
}

async fn run_ecdh_and_newkeys(
  rx: &mut SshRx,
  tx: &mut SshTx,
  cfg: &KexExchangeCfg<'_>,
  host_mode: HostKeyCheckMode<'_>,
) -> Result<[u8; 32]> {
  // Ephemeral X25519 key exchange (RFC 8731).
  let mut sk_raw = Zeroizing::new([0u8; 32]);
  getrandom::fill(sk_raw.as_mut()).map_err(|_| Error::Crypto("getrandom x25519"))?;
  let eph_secret = StaticSecret::from(*sk_raw);
  let eph_public = X25519Public::from(&eph_secret);
  let q_c = *eph_public.as_bytes();

  let mut init = SshBuf::with_msg(SSH_MSG_KEX_ECDH_INIT);
  init.bytes(&q_c);
  tx.send_packet(init.as_slice()).await?;

  // Per OpenSSH PROTOCOL §1.9: unexpected-packet filtering applies only to initial KEX,
  // while sequence-number resets after NEWKEYS persist across subsequent rekeys.
  let strict_kex_msg = cfg.session_id.is_none() && cfg.strict_kex;
  let reset_seq = cfg.strict_kex;
  let reply = recv_kex_phase_packet(rx, strict_kex_msg).await?;
  if reply.first().copied() != Some(SSH_MSG_KEX_ECDH_REPLY) {
    return Err(Error::Protocol(format!(
      "expected SSH_MSG_KEX_ECDH_REPLY, got {}",
      reply.first().copied().unwrap_or(0)
    )));
  }

  let mut rr = SshReader::new(&reply[1..]);
  let host_key_blob = rr.bytes()?;
  let q_s = rr.bytes()?;
  let sig_blob = rr.bytes()?;
  if rr.remaining() != 0 {
    return Err(Error::Protocol(
      "trailing bytes in SSH_MSG_KEX_ECDH_REPLY".into(),
    ));
  }
  if q_s.len() != 32 {
    return Err(Error::Crypto("invalid server curve25519 key length"));
  }
  let mut q_s_arr = [0u8; 32];
  q_s_arr.copy_from_slice(q_s);

  let shared = Zeroizing::new(
    eph_secret
      .diffie_hellman(&X25519Public::from(q_s_arr))
      .to_bytes(),
  );
  if shared.as_slice().ct_eq(&[0u8; 32]).unwrap_u8() == 1 {
    return Err(Error::Crypto("all-zero curve25519 shared secret"));
  }

  let mut k_mpint_buf = SshBuf::new();
  k_mpint_buf.mpint_unsigned(shared.as_slice());
  let k_mpint = Zeroizing::new(k_mpint_buf.into_vec());

  let t_script = KexTranscript {
    v_c: CLIENT_VERSION,
    v_s: cfg.server_banner,
    i_c: cfg.client_kex,
    i_s: cfg.server_kex,
    k_s: host_key_blob,
    q_c: &q_c,
    q_s,
    k_mpint: k_mpint.as_slice(),
  };
  let exchange_hash = compute_exchange_hash(&t_script);

  let server_pub = PublicKey::from_bytes(host_key_blob)?;
  let sig = Signature::try_from(sig_blob)?;
  if sig.algorithm().as_str() != cfg.neg.host_alg {
    return Err(Error::Protocol(format!(
      "host key signature algorithm mismatch: negotiated {}, got {}",
      cfg.neg.host_alg,
      sig.algorithm().as_str()
    )));
  }
  Verifier::verify(&server_pub, &exchange_hash, &sig)
    .map_err(|_| Error::Crypto("server host key signature mismatch"))?;

  match host_mode {
    HostKeyCheckMode::Initial(target) => {
      verify_known_host_pair_async(KnownHostCheck {
        host: target.host.clone(),
        hostname: target.hostname.clone(),
        port: target.port,
        server_key: server_pub.clone(),
        known_hosts_path: target.known_hosts_path.clone(),
        policy: target.host_key_policy,
      })
      .await?;
      rx.rekey.borrow_mut().host_key = Some(server_pub);
    }
    HostKeyCheckMode::Rekey(expected_opt) => {
      if let Some(expected) = expected_opt
        && expected.key_data() != server_pub.key_data()
      {
        return Err(Error::Crypto("server host key changed during rekey"));
      }
    }
  }

  let sid_slice = cfg.session_id.unwrap_or(&exchange_hash);
  let iv_c2s = Zeroizing::new(derive_key_bytes(
    k_mpint.as_slice(),
    &exchange_hash,
    b'A',
    sid_slice,
    cfg.neg.c2s.iv_len(),
  ));
  let iv_s2c = Zeroizing::new(derive_key_bytes(
    k_mpint.as_slice(),
    &exchange_hash,
    b'B',
    sid_slice,
    cfg.neg.s2c.iv_len(),
  ));
  let key_c2s = Zeroizing::new(derive_key_bytes(
    k_mpint.as_slice(),
    &exchange_hash,
    b'C',
    sid_slice,
    cfg.neg.c2s.key_len(),
  ));
  let key_s2c = Zeroizing::new(derive_key_bytes(
    k_mpint.as_slice(),
    &exchange_hash,
    b'D',
    sid_slice,
    cfg.neg.s2c.key_len(),
  ));

  let new_tx_cipher = CipherState::from_kex(cfg.neg.c2s, &iv_c2s, &key_c2s)?;
  let new_rx_cipher = CipherState::from_kex(cfg.neg.s2c, &iv_s2c, &key_s2c)?;

  // Send SSH_MSG_NEWKEYS under old tx cipher, then activate new tx cipher immediately (RFC 4253 §7.3).
  tx.send_packet(&[SSH_MSG_NEWKEYS]).await?;
  if reset_seq {
    tx.seq = 0;
  }
  tx.cipher = new_tx_cipher;

  let newkey_pkt = recv_kex_phase_packet(rx, strict_kex_msg).await?;
  if newkey_pkt.first().copied() != Some(SSH_MSG_NEWKEYS) || newkey_pkt.len() != 1 {
    return Err(Error::Protocol("expected SSH_MSG_NEWKEYS".into()));
  }
  if reset_seq {
    rx.seq = 0;
  }
  rx.cipher = new_rx_cipher;
  Ok(exchange_hash)
}

struct Negotiated {
  host_alg: &'static str,
  c2s: CipherKind,
  s2c: CipherKind,
  strict_kex: bool,
  skip_guessed_pkt: bool,
}

pub(crate) fn build_kex_init() -> Result<Vec<u8>> {
  let mut buf = SshBuf::with_msg(SSH_MSG_KEXINIT);
  let mut cookie = [0u8; 16];
  getrandom::fill(&mut cookie).map_err(|_| Error::Crypto("getrandom cookie"))?;
  buf.raw(&cookie);
  buf.name_list(CLIENT_KEX_ALG_LI);
  buf.name_list(CLIENT_HOST_ALG_LI);
  buf.name_list(CLIENT_CIPHER_ALG_LI);
  buf.name_list(CLIENT_CIPHER_ALG_LI);
  buf.name_list(CLIENT_MAC_ALG_LI);
  buf.name_list(CLIENT_MAC_ALG_LI);
  buf.name_list(CLIENT_COMP_ALG_LI);
  buf.name_list(CLIENT_COMP_ALG_LI);
  buf.str("");
  buf.str("");
  buf.bool(false);
  buf.u32(0);
  Ok(buf.into_vec())
}

fn name_list_contains(raw_list: &str, needle: &str) -> bool {
  !raw_list.is_empty() && raw_list.split(',').any(|item| item == needle)
}

fn name_list_first(raw_list: &str) -> Option<&str> {
  if raw_list.is_empty() {
    None
  } else {
    raw_list.split(',').next()
  }
}

fn pick_alg(client_li: &[&'static str], server_raw_list: &str, what: &str) -> Result<&'static str> {
  for &c in client_li {
    if name_list_contains(server_raw_list, c) {
      return Ok(c);
    }
  }
  Err(Error::Protocol(format!("no common ssh {what} algorithm")))
}

fn parse_and_negotiate(pkt: &[u8]) -> Result<Negotiated> {
  let mut r = SshReader::new(&pkt[1..]);
  let _cookie = r.take(16)?;
  let kex_s = r.str()?;
  let host_s = r.str()?;
  let enc_c2s_s = r.str()?;
  let enc_s2c_s = r.str()?;
  r.skip_str()?;
  r.skip_str()?;
  let comp_c2s_s = r.str()?;
  let comp_s2c_s = r.str()?;
  r.skip_str()?;
  r.skip_str()?;
  let first_kex_packet_follows = r.bool()?;
  let _reserved = r.u32()?;

  let kex_alg = pick_alg(
    &["curve25519-sha256", "curve25519-sha256@libssh.org"],
    kex_s,
    "kex",
  )?;
  let host_alg = pick_alg(CLIENT_HOST_ALG_LI, host_s, "host key")?;
  let enc_c2s = pick_alg(CLIENT_CIPHER_ALG_LI, enc_c2s_s, "c2s cipher")?;
  let enc_s2c = pick_alg(CLIENT_CIPHER_ALG_LI, enc_s2c_s, "s2c cipher")?;
  let _ = pick_alg(CLIENT_COMP_ALG_LI, comp_c2s_s, "c2s compression")?;
  let _ = pick_alg(CLIENT_COMP_ALG_LI, comp_s2c_s, "s2c compression")?;

  let c2s = CipherKind::from_name(enc_c2s)
    .ok_or_else(|| Error::Protocol(format!("unsupported c2s cipher {enc_c2s}")))?;
  let s2c = CipherKind::from_name(enc_s2c)
    .ok_or_else(|| Error::Protocol(format!("unsupported s2c cipher {enc_s2c}")))?;
  let strict_kex = name_list_contains(kex_s, "kex-strict-s-v00@openssh.com");
  let guess_ok =
    name_list_first(kex_s) == Some(kex_alg) && name_list_first(host_s) == Some(host_alg);
  let skip_guessed_pkt = first_kex_packet_follows && !guess_ok;
  Ok(Negotiated {
    host_alg,
    c2s,
    s2c,
    strict_kex,
    skip_guessed_pkt,
  })
}

struct KexTranscript<'a> {
  v_c: &'a str,
  v_s: &'a str,
  i_c: &'a [u8],
  i_s: &'a [u8],
  k_s: &'a [u8],
  q_c: &'a [u8],
  q_s: &'a [u8],
  k_mpint: &'a [u8],
}

fn hash_ssh_bytes(d: &mut Sha256, data: &[u8]) {
  let take = data.len().min(u32::MAX as usize);
  d.update((take as u32).to_be_bytes());
  d.update(&data[..take]);
}

fn compute_exchange_hash(t: &KexTranscript<'_>) -> [u8; 32] {
  let mut d = Sha256::new();
  hash_ssh_bytes(&mut d, t.v_c.as_bytes());
  hash_ssh_bytes(&mut d, t.v_s.as_bytes());
  hash_ssh_bytes(&mut d, t.i_c);
  hash_ssh_bytes(&mut d, t.i_s);
  hash_ssh_bytes(&mut d, t.k_s);
  hash_ssh_bytes(&mut d, t.q_c);
  hash_ssh_bytes(&mut d, t.q_s);
  d.update(t.k_mpint);
  d.finalize().into()
}

pub(crate) fn derive_key_bytes(
  k_mpint: &[u8],
  exchange_hash: &[u8; 32],
  letter: u8,
  session_id: &[u8],
  needed: usize,
) -> Vec<u8> {
  if needed == 0 {
    return Vec::new();
  }
  let mut out = Vec::with_capacity(needed + 32);
  let mut d = Sha256::new();
  d.update(k_mpint);
  d.update(exchange_hash);
  d.update([letter]);
  d.update(session_id);
  out.extend_from_slice(&d.finalize());

  while out.len() < needed {
    let mut ext = Sha256::new();
    ext.update(k_mpint);
    ext.update(exchange_hash);
    ext.update(&out);
    out.extend_from_slice(&ext.finalize());
  }
  out.truncate(needed);
  out
}
