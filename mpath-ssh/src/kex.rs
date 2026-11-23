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
  known_hosts::verify_known_host_pair,
  transport::{CLIENT_VERSION, SshTransport},
  wire::{SshBuf, SshReader},
};

const SSH_MSG_KEXINIT: u8 = 20;
const SSH_MSG_NEWKEYS: u8 = 21;
const SSH_MSG_KEX_ECDH_INIT: u8 = 30;
const SSH_MSG_KEX_ECDH_REPLY: u8 = 31;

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

  // Ephemeral X25519 key exchange (RFC 8731).
  let mut sk_bytes = Zeroizing::new([0u8; 32]);
  getrandom::fill(sk_bytes.as_mut()).map_err(|_| Error::Crypto("getrandom x25519"))?;
  let eph_secret = StaticSecret::from(*sk_bytes);
  let eph_public = X25519Public::from(&eph_secret);
  let q_c = *eph_public.as_bytes();

  let mut init = SshBuf::with_msg(SSH_MSG_KEX_ECDH_INIT);
  init.bytes(&q_c);
  transport.send_packet(init.as_slice()).await?;

  let reply = transport.recv_kex_packet().await?;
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
    v_s: &server_banner,
    i_c: &client_kex,
    i_s: &server_kex,
    k_s: host_key_blob,
    q_c: &q_c,
    q_s,
    k_mpint: k_mpint.as_slice(),
  };
  let exchange_hash = compute_exchange_hash(&t_script);

  let server_pub = PublicKey::from_bytes(host_key_blob)?;
  let sig = Signature::try_from(sig_blob)?;
  if sig.algorithm().as_str() != neg.host_alg {
    return Err(Error::Protocol(format!(
      "host key signature algorithm mismatch: negotiated {}, got {}",
      neg.host_alg,
      sig.algorithm().as_str()
    )));
  }
  Verifier::verify(&server_pub, &exchange_hash, &sig)
    .map_err(|_| Error::Crypto("server host key signature mismatch"))?;

  verify_known_host_pair(
    &target.host,
    &target.hostname,
    target.port,
    &server_pub,
    target.known_hosts_path.as_deref(),
    target.host_key_policy,
  )?;

  if transport.session_id.is_empty() {
    transport.session_id = exchange_hash.to_vec();
  }

  // Send SSH_MSG_NEWKEYS and await peer SSH_MSG_NEWKEYS.
  transport.send_packet(&[SSH_MSG_NEWKEYS]).await?;
  if neg.strict_kex {
    transport.tx.seq = 0;
  }

  let newkeys = transport.recv_kex_packet().await?;
  if newkeys.first().copied() != Some(SSH_MSG_NEWKEYS) || newkeys.len() != 1 {
    return Err(Error::Protocol("expected SSH_MSG_NEWKEYS".into()));
  }
  if neg.strict_kex {
    transport.rx.seq = 0;
  }

  let iv_c2s = Zeroizing::new(derive_key_bytes(
    k_mpint.as_slice(),
    &exchange_hash,
    b'A',
    &transport.session_id,
    neg.c2s.iv_len(),
  ));
  let iv_s2c = Zeroizing::new(derive_key_bytes(
    k_mpint.as_slice(),
    &exchange_hash,
    b'B',
    &transport.session_id,
    neg.s2c.iv_len(),
  ));
  let key_c2s = Zeroizing::new(derive_key_bytes(
    k_mpint.as_slice(),
    &exchange_hash,
    b'C',
    &transport.session_id,
    neg.c2s.key_len(),
  ));
  let key_s2c = Zeroizing::new(derive_key_bytes(
    k_mpint.as_slice(),
    &exchange_hash,
    b'D',
    &transport.session_id,
    neg.s2c.key_len(),
  ));

  transport.tx.cipher = CipherState::from_kex(neg.c2s, &iv_c2s, &key_c2s)?;
  transport.rx.cipher = CipherState::from_kex(neg.s2c, &iv_s2c, &key_s2c)?;
  Ok(())
}

struct Negotiated {
  host_alg: String,
  c2s: CipherKind,
  s2c: CipherKind,
  strict_kex: bool,
  skip_guessed_pkt: bool,
}

fn build_kex_init() -> Result<Vec<u8>> {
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

fn pick_alg(client_li: &[&str], server_li: &[&str], what: &str) -> Result<String> {
  for c in client_li {
    if server_li.contains(c) {
      return Ok((*c).to_string());
    }
  }
  Err(Error::Protocol(format!("no common ssh {what} algorithm")))
}

fn parse_and_negotiate(pkt: &[u8]) -> Result<Negotiated> {
  let mut r = SshReader::new(&pkt[1..]);
  let _cookie = r.take(16)?;
  let kex_s = r.name_list()?;
  let host_s = r.name_list()?;
  let enc_c2s_s = r.name_list()?;
  let enc_s2c_s = r.name_list()?;
  let _mac_c2s_s = r.name_list()?;
  let _mac_s2c_s = r.name_list()?;
  let comp_c2s_s = r.name_list()?;
  let comp_s2c_s = r.name_list()?;
  let _lang_c2s_s = r.name_list()?;
  let _lang_s2c_s = r.name_list()?;
  let first_kex_packet_follows = r.bool()?;
  let _reserved = r.u32()?;

  let kex_alg = pick_alg(
    &["curve25519-sha256", "curve25519-sha256@libssh.org"],
    &kex_s,
    "kex",
  )?;
  let host_alg = pick_alg(CLIENT_HOST_ALG_LI, &host_s, "host key")?;
  let enc_c2s = pick_alg(CLIENT_CIPHER_ALG_LI, &enc_c2s_s, "c2s cipher")?;
  let enc_s2c = pick_alg(CLIENT_CIPHER_ALG_LI, &enc_s2c_s, "s2c cipher")?;
  let _ = pick_alg(CLIENT_COMP_ALG_LI, &comp_c2s_s, "c2s compression")?;
  let _ = pick_alg(CLIENT_COMP_ALG_LI, &comp_s2c_s, "s2c compression")?;

  let c2s = CipherKind::from_name(&enc_c2s)
    .ok_or_else(|| Error::Protocol(format!("unsupported c2s cipher {enc_c2s}")))?;
  let s2c = CipherKind::from_name(&enc_s2c)
    .ok_or_else(|| Error::Protocol(format!("unsupported s2c cipher {enc_s2c}")))?;
  let strict_kex = kex_s.contains(&"kex-strict-s-v00@openssh.com");
  let guess_ok =
    kex_s.first().is_some_and(|s| *s == kex_alg) && host_s.first().is_some_and(|s| *s == host_alg);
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

fn compute_exchange_hash(t: &KexTranscript<'_>) -> [u8; 32] {
  let mut h_buf = SshBuf::new();
  h_buf.str(t.v_c);
  h_buf.str(t.v_s);
  h_buf.bytes(t.i_c);
  h_buf.bytes(t.i_s);
  h_buf.bytes(t.k_s);
  h_buf.bytes(t.q_c);
  h_buf.bytes(t.q_s);
  h_buf.raw(t.k_mpint);
  Sha256::digest(h_buf.as_slice()).into()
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
