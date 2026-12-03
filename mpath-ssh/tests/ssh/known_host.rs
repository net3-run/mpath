use std::{fs, io::Write};

use aok::{OK, Void};
use getrandom::{SysRng, rand_core::UnwrapErr};
use hmac::{Hmac, KeyInit, Mac};
use mpath_ssh::{Error, HostKeyPolicy, verify_known_host};
use sha1::Sha1;
use ssh_encoding::base64::{Base64, Encoding};
use ssh_key::{Algorithm, EcdsaCurve, PrivateKey};

use crate::common::{temp_path, test_key};

#[test]
fn known_hosts_hashed_and_accept_new() -> Void {
  let kp = test_key(3);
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
  let wrong = test_key(4);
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
  // Hostnames with whitespace/newlines or known_hosts syntax characters must be rejected.
  for bad in [
    "bad host\n127.0.0.1",
    "@revoked",
    "!negated.example",
    "a|b.example",
    "[bracket].example",
  ] {
    let bad_host = verify_known_host(
      bad,
      22,
      kp.public_key(),
      Some(&kh),
      HostKeyPolicy::AcceptNew,
    )
    .expect_err("invalid host token must be rejected");
    assert!(
      matches!(bad_host, Error::Protocol(_)),
      "for {bad}: {bad_host:?}"
    );
  }
  // Mixed-case hostnames match case-insensitively against stored lowercase entries.
  verify_known_host(
    "Host-A.Example",
    2222,
    kp.public_key(),
    Some(&kh),
    HostKeyPolicy::Strict,
  )?;
  let _ = fs::remove_file(&kh);
  OK
}

#[test]
fn known_hosts_multi_algorithm_and_revoked_marker() -> Void {
  let kh = temp_path("multi-algo-known-hosts");
  let ed_ok = test_key(41);
  let ed_bad = test_key(42);
  let ed_revoked = test_key(43);
  let mut rng = UnwrapErr(SysRng);
  let ecdsa_other = PrivateKey::random(
    &mut rng,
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
