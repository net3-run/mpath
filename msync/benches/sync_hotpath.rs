//! Criterion microbenchmarks for the `msync` hot path.
//!
//! Three measurements:
//! - `pack_batch/encode_compress_decode_unpack_256k`: super-slab encode, compress,
//!   decompress, and zero-copy unpack of 128 small files.
//! - `mux/reassemble_256k_in_4k_chunks`: per-stream frame reassembly from 4 KiB
//!   multipath chunks.
//! - `catalog/rbsr_summarise_split_root_4096`: RBSR summary, split, and tree root
//!   digest over 4096 catalog entries.

use std::{hint::black_box, num::NonZeroU8};

use autozstd::Type;
use bytes::Bytes;
use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use msync::{
  AreaSlice, CatalogEntry, Compressor, Entry, PACK_BATCH_MAX, PackBatch, Path, PayloadDigest,
  ReconciliationIndex, ReconciliationRange, StreamFrameMux, SubspaceId, SyncCatalog, SyncFrame,
  Timestamp, empty_chunk_li, encode_wire_frame,
};

const ITEM_CNT: usize = 128;
const ITEM_BYTE: usize = 2 * 1024;
const MUX_PAYLOAD_BYTE: usize = 256 * 1024;
const MUX_CHUNK_BYTE: usize = 4 * 1024;
const CATALOG_CNT: usize = 4_096;
const CATALOG_FOLDER_CNT: usize = 64;
const SPLIT_K: u8 = 8;

fn compressible_payload(total: usize) -> Vec<u8> {
  let unit = b"pub fn msync_hotpath_compressible_unit() -> u64 { 0x1234_5678_9abc_def0 }\n";
  let mut buf = Vec::with_capacity(total);
  while buf.len() < total {
    let take = unit.len().min(total - buf.len());
    buf.extend_from_slice(&unit[..take]);
  }
  buf
}

fn bench_pack_batch(c: &mut Criterion) {
  let mut group = c.benchmark_group("pack_batch");
  group.throughput(Throughput::Bytes(
    u64::try_from(ITEM_CNT * ITEM_BYTE).expect("fits u64"),
  ));

  let mut item_li = Vec::with_capacity(ITEM_CNT);
  for idx in 0..ITEM_CNT {
    let data = compressible_payload(ITEM_BYTE);
    item_li.push((
      format!("dir{:02}/item_{idx:03}.bin", idx % CATALOG_FOLDER_CNT),
      u64::try_from(idx).expect("fits u64"),
      PayloadDigest::hash(&data),
      Bytes::from(data),
    ));
  }
  let mut compressor = Compressor::new(None);

  group.bench_function("encode_compress_decode_unpack_256k", |b| {
    b.iter(|| {
      let raw = PackBatch::encode_item_li_owned(&item_li).expect("pack batch must encode");
      let (kind, encoded) = compressor.encode_owned(raw, 0);
      let decoded =
        Compressor::decode_payload(u8::from(kind), Bytes::from(encoded), PACK_BATCH_MAX)
          .expect("pack batch payload must decode");
      let batch = PackBatch::from_bytes_owned(decoded).expect("pack batch must parse");
      black_box(batch.into_unpack().expect("pack batch entries must verify"));
    });
  });
  group.finish();
}

fn bench_mux(c: &mut Criterion) {
  let mut group = c.benchmark_group("mux");
  let payload = vec![0xA5u8; MUX_PAYLOAD_BYTE];
  let frame = SyncFrame::DataFrame {
    req_id: 7,
    path: Path::parse("burst.bin").expect("valid path"),
    chunk_index: 0,
    offset: 0,
    raw_len: u32::try_from(MUX_PAYLOAD_BYTE).expect("fits u32"),
    chunk_digest: PayloadDigest::hash(&payload).to_digest(),
    comp_type: u8::from(Type::Raw),
    payload: Bytes::from(payload),
  };
  let wire = encode_wire_frame(&frame).expect("frame must encode");
  group.throughput(Throughput::Bytes(
    u64::try_from(wire.len()).expect("fits u64"),
  ));
  let chunk_li: Vec<&[u8]> = wire.chunks(MUX_CHUNK_BYTE).collect();

  group.bench_function("reassemble_256k_in_4k_chunks", |b| {
    b.iter(|| {
      let mut mux = StreamFrameMux::new();
      let mut frame_cnt = 0usize;
      for &chunk in &chunk_li {
        frame_cnt += mux.push(3, chunk).expect("mux must accept chunk").len();
      }
      black_box(frame_cnt);
    });
  });
  group.finish();
}

fn bench_catalog(c: &mut Criterion) {
  let mut group = c.benchmark_group("catalog");
  group.throughput(Throughput::Elements(
    u64::try_from(CATALOG_CNT).expect("fits u64"),
  ));

  let subspace = SubspaceId::from_bytes([0x42; 32]);
  let mut catalog = SyncCatalog::new();
  for idx in 0..CATALOG_CNT {
    let path = Path::parse(&format!(
      "folder{:02}/sub{:02}/file_{idx:04}.bin",
      idx % CATALOG_FOLDER_CNT,
      idx / CATALOG_FOLDER_CNT
    ))
    .expect("valid path");
    let len = u64::try_from(idx).expect("fits u64") + 1;
    let entry = Entry::new(
      subspace,
      path,
      Timestamp::new(1_700_000_000_000_000_000 + len),
      len,
      PayloadDigest::hash(&len.to_be_bytes()),
    );
    catalog.put(CatalogEntry::live(entry, len, empty_chunk_li()));
  }

  let root_slice = AreaSlice {
    subspace: Some(subspace),
    path_prefix: Path::root(),
    range: ReconciliationRange {
      start: ReconciliationIndex {
        timestamp: Timestamp::ZERO,
        path: Path::root(),
        subspace: SubspaceId::MIN,
      },
      end: None,
    },
  };
  let k = NonZeroU8::new(SPLIT_K).expect("nonzero");

  group.bench_function("rbsr_summarise_split_root_4096", |b| {
    b.iter(|| {
      let summary = catalog.summarise_slice(&root_slice);
      let part_li = catalog.split_slice(&root_slice, k);
      let root_digest = catalog.directory_root_digest(&Path::root());
      black_box((summary, part_li, root_digest));
    });
  });
  group.finish();
}

criterion_group!(hotpath, bench_pack_batch, bench_mux, bench_catalog);
criterion_main!(hotpath);
