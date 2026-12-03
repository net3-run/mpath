use std::hint::black_box;

use aes_gcm::{
  Aes128Gcm,
  aead::{AeadInOut, KeyInit},
};
use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use mpath_obfs::{OBFS_AEAD_HDR_LEN, OBFS_HDR_LEN, ObfsKey, ReplayTable};

fn bench_obfs_vs_aead(c: &mut Criterion) {
  let uuid = [0x5Au8; 16];
  let obfs_key = ObfsKey::from_uuid(uuid);
  let aead = Aes128Gcm::new_from_slice(&uuid).expect("16-byte key");
  let aead_nonce = [0x11u8; 12].into();

  let mut group = c.benchmark_group("obfs_vs_aes128gcm");
  for size in [64usize, 512, 1400] {
    group.throughput(Throughput::Bytes(size as u64));

    group.bench_with_input(
      BenchmarkId::new("ihash_obfs_seal_open", size),
      &size,
      |b, &sz| {
        let mut buf = vec![0xA5u8; OBFS_HDR_LEN + sz];
        let mut ctr = 0u64;
        b.iter(|| {
          ctr = ctr.wrapping_add(1);
          let n = obfs_key
            .seal_in_place(true, ctr, &mut buf, sz)
            .expect("seal");
          let plain = obfs_key.open_in_place(&mut buf[..n]).expect("open");
          black_box(plain.len());
        });
      },
    );

    group.bench_with_input(
      BenchmarkId::new("aes128gcm_seal_open", size),
      &size,
      |b, &sz| {
        let mut buf = vec![0xA5u8; sz + 16];
        b.iter(|| {
          let tag = aead
            .encrypt_inout_detached(&aead_nonce, b"", (&mut buf[..sz]).into())
            .expect("encrypt");
          aead
            .decrypt_inout_detached(&aead_nonce, b"", (&mut buf[..sz]).into(), &tag)
            .expect("decrypt");
          black_box(buf[0]);
        });
      },
    );

    group.bench_with_input(
      BenchmarkId::new("obfs_aead128_seal_open", size),
      &size,
      |b, &sz| {
        let mut buf = vec![0xA5u8; OBFS_AEAD_HDR_LEN + sz];
        let mut ctr = 0u64;
        b.iter(|| {
          ctr = ctr.wrapping_add(1);
          let n = obfs_key
            .seal_aead_in_place(&aead, true, ctr, &mut buf, sz)
            .expect("seal");
          let plain = obfs_key
            .open_aead_in_place(&aead, &mut buf[..n], None)
            .expect("open");
          black_box(plain.len());
        });
      },
    );

    group.bench_with_input(
      BenchmarkId::new("obfs_aegis128l_seal_open", size),
      &size,
      |b, &sz| {
        let mut buf = vec![0xA5u8; OBFS_AEAD_HDR_LEN + sz];
        let mut ctr = 0u64;
        let mut table = ReplayTable::new();
        b.iter(|| {
          ctr = ctr.wrapping_add(1);
          let n = obfs_key
            .seal_aegis_in_place(true, ctr, &mut buf, sz)
            .expect("seal");
          let plain = obfs_key
            .open_aegis_in_place(&mut buf[..n], Some((true, &mut table)))
            .expect("open");
          black_box(plain.len());
        });
      },
    );
  }
  group.finish();
}

criterion_group!(benches, bench_obfs_vs_aead);
criterion_main!(benches);
