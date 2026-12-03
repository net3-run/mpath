use std::{
  env::{self, consts},
  fs,
  hint::black_box,
  process::Command,
  time::{Duration, Instant},
};

use aes_gcm::{
  Aes128Gcm,
  aead::{AeadInOut, KeyInit},
};
use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

const FNV_OFFSET: u64 = 0xCBF2_9CE4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01B3;

/// Shared codec harness trait for fair in-place packet seal + open comparison.
pub trait PacketCodecBench {
  /// Stable lowercase identifier emitted in JSON results.
  const NAME: &'static str;

  /// Seals and opens a `payload_len`-byte packet in place inside `buf`, returning opened length.
  fn seal_open(&mut self, buf: &mut [u8], payload_len: usize) -> usize;

  /// Runs one deterministic sample for parity fingerprinting.
  fn sample_digest(&mut self, buf: &mut [u8], payload_len: usize) -> u64;
}

/// Zero-encryption `mpath-obfs` (`ihash`) codec harness.
pub struct ObfsCodec {
  key: ObfsKey,
  ctr: u64,
}

impl ObfsCodec {
  #[must_use]
  pub fn new(uuid: [u8; 16]) -> Self {
    Self {
      key: ObfsKey::from_uuid(uuid),
      ctr: 0,
    }
  }
}

impl PacketCodecBench for ObfsCodec {
  const NAME: &'static str = "ihash_obfs";

  #[inline]
  fn seal_open(&mut self, buf: &mut [u8], payload_len: usize) -> usize {
    self.ctr = self.ctr.wrapping_add(1);
    let n = self
      .key
      .seal_in_place(true, self.ctr, buf, payload_len)
      .expect("obfs seal");
    let plain = self.key.open_in_place(&mut buf[..n]).expect("obfs open");
    plain.len()
  }

  fn sample_digest(&mut self, buf: &mut [u8], payload_len: usize) -> u64 {
    let fixed_key = ObfsKey::from_uuid([0x5A; 16]);
    let n = fixed_key
      .seal_in_place(true, 1, buf, payload_len)
      .expect("obfs parity seal");
    let h_wire = mix_hash(0x4F42_4653_u64 ^ FNV_OFFSET, &buf[..n]);
    let plain = fixed_key
      .open_in_place(&mut buf[..n])
      .expect("obfs parity open");
    mix_hash(h_wire, plain)
  }
}

/// Standard AES-128-GCM AEAD harness (comparable to Mosh SSP cipher overhead).
pub struct Aes128GcmCodec {
  aead: Aes128Gcm,
}

impl Aes128GcmCodec {
  #[must_use]
  pub fn new(key_byte_li: [u8; 16]) -> Self {
    Self {
      aead: Aes128Gcm::new_from_slice(&key_byte_li).expect("16-byte key"),
    }
  }
}

impl PacketCodecBench for Aes128GcmCodec {
  const NAME: &'static str = "aes128gcm";

  #[inline]
  fn seal_open(&mut self, buf: &mut [u8], payload_len: usize) -> usize {
    let tag = self
      .aead
      .encrypt_inout_detached(
        (&[0x11u8; 12]).into(),
        b"",
        (&mut buf[..payload_len]).into(),
      )
      .expect("aead encrypt");
    buf[payload_len..payload_len + 16].copy_from_slice(&tag);
    self
      .aead
      .decrypt_inout_detached(
        (&[0x11u8; 12]).into(),
        b"",
        (&mut buf[..payload_len]).into(),
        &tag,
      )
      .expect("aead decrypt");
    payload_len
  }

  fn sample_digest(&mut self, buf: &mut [u8], payload_len: usize) -> u64 {
    let tag = self
      .aead
      .encrypt_inout_detached(
        (&[0x11u8; 12]).into(),
        b"",
        (&mut buf[..payload_len]).into(),
      )
      .expect("aead parity encrypt");
    let h_wire = mix_hash(
      mix_hash(0x4145_4144_u64 ^ FNV_OFFSET, &buf[..payload_len]),
      &tag,
    );
    self
      .aead
      .decrypt_inout_detached(
        (&[0x11u8; 12]).into(),
        b"",
        (&mut buf[..payload_len]).into(),
        &tag,
      )
      .expect("aead parity decrypt");
    mix_hash(h_wire, &buf[..payload_len])
  }
}

/// Deterministically mixes `byte_li` into `acc` using 64-bit FNV-1a.
#[must_use]
#[inline]
pub fn mix_hash(mut acc: u64, byte_li: &[u8]) -> u64 {
  for &b in byte_li {
    acc ^= u64::from(b);
    acc = acc.wrapping_mul(FNV_PRIME);
  }
  acc
}

/// Measures median nanoseconds per operation across `round_cnt` timed batches of `iter_cnt` iterations.
pub fn bench_median_ns<F>(round_cnt: usize, iter_cnt: usize, mut f: F) -> f64
where
  F: FnMut(),
{
  // Warmup
  for _ in 0..(iter_cnt / 8).max(4) {
    f();
  }
  let mut sample_li = Vec::with_capacity(round_cnt);
  for _ in 0..round_cnt {
    let t0 = Instant::now();
    for _ in 0..iter_cnt {
      f();
    }
    let dt = t0.elapsed().as_nanos() as f64;
    sample_li.push(dt / iter_cnt as f64);
  }
  sample_li.sort_by(f64::total_cmp);
  sample_li[sample_li.len() / 2]
}

/// Benchmarks any [`PacketCodecBench`] implementation on a fixed payload size.
pub fn run_codec_bench<C: PacketCodecBench>(
  codec: &mut C,
  size: usize,
  round_cnt: usize,
  iter_cnt: usize,
) -> (f64, f64, u64) {
  let cap = OBFS_HDR_LEN + size + 16;
  let mut buf = vec![0xA5u8; cap];
  let parity = mix_hash(codec.sample_digest(&mut buf, size), C::NAME.as_bytes());
  let ns_per_op = bench_median_ns(round_cnt, iter_cnt, || {
    let out = codec.seal_open(black_box(&mut buf), size);
    black_box(out);
  });
  let mib_per_s = if ns_per_op > 0.0 {
    (size as f64 / (1024.0 * 1024.0)) / (ns_per_op * 1e-9)
  } else {
    0.0
  };
  (ns_per_op, mib_per_s, parity)
}

/// Returns median and p95 latency in microseconds for a sample slice.
#[must_use]
pub fn latency_stats_us(sample_li: &[Duration]) -> (f64, f64) {
  if sample_li.is_empty() {
    return (0.0, 0.0);
  }
  let mut us_li: Vec<f64> = sample_li
    .iter()
    .map(|d| d.as_secs_f64() * 1_000_000.0)
    .collect();
  us_li.sort_by(f64::total_cmp);
  let mid = us_li[us_li.len() / 2];
  let p95_idx = ((us_li.len() - 1) * 95) / 100;
  (mid, us_li[p95_idx])
}

/// Collects portable `(os, arch, cpu_model)` metadata for JSON telemetry.
#[must_use]
pub fn host_meta() -> (&'static str, &'static str, String) {
  let cpu = detect_cpu_model();
  (consts::OS, consts::ARCH, cpu)
}

fn detect_cpu_model() -> String {
  if cfg!(target_os = "linux")
    && let Ok(txt) = fs::read_to_string("/proc/cpuinfo")
  {
    for key in ["model name", "Hardware", "Processor", "cpu model"] {
      for line in txt.lines() {
        if let Some(rest) = line.strip_prefix(key)
          && let Some((_, val)) = rest.split_once(':')
        {
          let trimmed = val.trim();
          if !trimmed.is_empty() {
            return trimmed.to_string();
          }
        }
      }
    }
  }
  if cfg!(target_os = "macos")
    && let Ok(out) = Command::new("sysctl")
      .args(["-n", "machdep.cpu.brand_string"])
      .output()
    && out.status.success()
  {
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !s.is_empty() {
      return s;
    }
  }
  if let Ok(val) = env::var("PROCESSOR_IDENTIFIER") {
    let trimmed = val.trim();
    if !trimmed.is_empty() {
      return trimmed.to_string();
    }
  }
  format!("{}-{}", consts::OS, consts::ARCH)
}
