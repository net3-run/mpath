//! Peer `ChunkNeed` selection must never degrade into a whole-file retransmit.

use bytes::Bytes;
use msync::{
  CatalogEntry, ChunkMeta, ChunkSelection, Entry, Path as WillowPath, PayloadDigest, SubspaceId,
  Timestamp, test_support::selection_index_li,
};

fn entry(chunk_cnt: usize) -> CatalogEntry {
  let len = (chunk_cnt * 10) as u64;
  let chunk_li: Vec<ChunkMeta> = (0..chunk_cnt)
    .map(|_| ChunkMeta {
      len: 10,
      digest: [0u8; 16],
    })
    .collect();
  CatalogEntry::live(
    Entry::new(
      SubspaceId::MIN,
      WillowPath::parse("a.bin").expect("valid path"),
      Timestamp::new(0),
      len,
      PayloadDigest::ZERO,
    ),
    len,
    chunk_li,
  )
}

#[test]
fn empty_index_list_requests_nothing() {
  let entry = entry(3);
  assert!(selection_index_li(&entry, &ChunkSelection::IndexList(Vec::new())).is_none());
}

#[test]
fn zero_bitmask_requests_nothing() {
  let entry = entry(3);
  let selection = ChunkSelection::Bitmask {
    total_chunk_cnt: 3,
    mask: Bytes::from_static(&[0]),
  };
  assert!(selection_index_li(&entry, &selection).is_none());
}

#[test]
fn full_file_requests_every_chunk() {
  let e = entry(3);
  assert_eq!(
    selection_index_li(&e, &ChunkSelection::FullFile),
    Some(vec![0, 1, 2])
  );
  assert!(selection_index_li(&entry(0), &ChunkSelection::FullFile).is_none());
}
